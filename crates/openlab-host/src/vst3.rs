use anyhow::{Context, Result, ensure};
use libloading::os::windows::Library;
use openlab_project::WavInput;
use std::{ffi::c_char, path::Path, ptr};
use vst3::{
    Class, ComPtr, ComWrapper, Interface,
    Steinberg::{
        self as s, IPluginBaseTrait, IPluginFactory2Trait, IPluginFactory3Trait,
        IPluginFactoryTrait,
        Vst::{
            self as v, IAudioProcessorTrait, IComponent, IComponentTrait, IHostApplication,
            IHostApplicationTrait, String128,
        },
    },
};

type ModuleLifecycle = unsafe extern "system" fn() -> bool;
type GetFactory = unsafe extern "system" fn() -> *mut s::IPluginFactory;

struct Host;

impl Class for Host {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for Host {
    unsafe fn getName(&self, name: *mut String128) -> s::tresult {
        if name.is_null() {
            return s::kInvalidArgument;
        }
        let mut value = [0; 128];
        for (dst, src) in value.iter_mut().zip("OpenLab Audio Check".encode_utf16()) {
            *dst = src;
        }
        // VST3 supplies writable space for exactly one String128.
        unsafe { name.write(value) };
        s::kResultOk
    }

    unsafe fn createInstance(
        &self,
        _: *mut s::TUID,
        _: *mut s::TUID,
        result: *mut *mut std::ffi::c_void,
    ) -> s::tresult {
        if !result.is_null() {
            unsafe { result.write(ptr::null_mut()) };
        }
        s::kNoInterface
    }
}

pub fn probe(path: &Path) -> Result<()> {
    with_factory(path, inspect_factory)
}

fn with_factory(
    path: &Path,
    run: impl FnOnce(&ComPtr<s::IPluginFactory>, *mut s::FUnknown) -> Result<()>,
) -> Result<()> {
    let library = super::library(path)?;
    // The worker validated the PE header and loads only explicitly selected modules.
    let factory = unsafe { library.get::<GetFactory>(b"GetPluginFactory\0") }
        .context("Missing VST3 GetPluginFactory")?;
    if let Ok(init) = unsafe { library.get::<ModuleLifecycle>(b"InitDll\0") } {
        ensure!(unsafe { init() }, "VST3 InitDll rejected initialization");
    }
    let result = (|| {
        // Keep the host and COM objects alive through each operation, then release before ExitDll.
        let host = ComWrapper::new(Host)
            .to_com_ptr::<IHostApplication>()
            .context("No host context")?;
        let host_context = host.as_ptr().cast::<s::FUnknown>();
        let factory =
            unsafe { ComPtr::from_raw(factory()) }.context("VST3 factory returned null")?;
        if let Some(factory3) = factory.cast::<s::IPluginFactory3>() {
            unsafe { factory3.setHostContext(host_context) };
        }
        run(&factory, host_context)
    })();
    let exited = exit_module(&library);
    result.and(exited)
}

fn exit_module(library: &Library) -> Result<()> {
    if let Ok(exit) = unsafe { library.get::<ModuleLifecycle>(b"ExitDll\0") } {
        ensure!(unsafe { exit() }, "VST3 ExitDll returned failure");
    }
    Ok(())
}

fn inspect_factory(
    factory: &ComPtr<s::IPluginFactory>,
    host_context: *mut s::FUnknown,
) -> Result<()> {
    let factory2 = factory.cast::<s::IPluginFactory2>();
    let mut info = unsafe { std::mem::zeroed::<s::PFactoryInfo>() };
    let vendor = if unsafe { factory.getFactoryInfo(&mut info) } == s::kResultOk {
        text(&info.vendor)
    } else {
        String::new()
    };
    let count = unsafe { factory.countClasses() };
    ensure!(
        (1..=4096).contains(&count),
        "Invalid VST3 class count {count}"
    );
    let mut audio = 0;
    let mut failures = 0;
    for index in 0..count {
        let mut class = unsafe { std::mem::zeroed::<s::PClassInfo>() };
        if unsafe { factory.getClassInfo(index, &mut class) } != s::kResultOk {
            failures += 1;
            eprintln!("Could not read VST3 class {index}");
            continue;
        }
        if text(&class.category) != "Audio Module Class" {
            continue;
        }
        audio += 1;
        let mut extra = unsafe { std::mem::zeroed::<s::PClassInfo2>() };
        let has_extra = factory2.as_ref().is_some_and(|factory| unsafe {
            factory.getClassInfo2(index, &mut extra) == s::kResultOk
        });
        let id: String = class
            .cid
            .iter()
            .map(|byte| format!("{:02x}", *byte as u8))
            .collect();
        let details = format!(
            "{id}  {}  {}  {}  {}",
            text(&class.name),
            if has_extra && extra.vendor[0] != 0 {
                text(&extra.vendor)
            } else {
                vendor.clone()
            },
            text(&extra.version),
            text(&extra.subCategories),
        );
        match with_component(factory, &class.cid, host_context, |_| Ok(())) {
            Ok(()) => println!("Initialized and terminated {details}"),
            Err(error) => {
                failures += 1;
                eprintln!("Could not initialize {details}: {error}");
            }
        }
    }
    ensure!(
        audio > 0,
        "VST3 factory returned no audio component classes"
    );
    ensure!(
        failures == 0,
        "{failures} VST3 class queries or instances failed"
    );
    Ok(())
}

fn with_component(
    factory: &ComPtr<s::IPluginFactory>,
    id: &s::TUID,
    host: *mut s::FUnknown,
    run: impl FnOnce(&ComPtr<IComponent>) -> Result<()>,
) -> Result<()> {
    let mut object = ptr::null_mut();
    // The class identifies an audio module. Request the IComponent interface explicitly.
    let created = unsafe {
        factory.createInstance(id.as_ptr(), IComponent::IID.as_ptr().cast(), &mut object)
    };
    ensure!(
        created == s::kResultOk,
        "VST3 createInstance returned {created}"
    );
    let component = unsafe { ComPtr::<IComponent>::from_raw(object.cast()) }
        .context("VST3 component was null")?;
    let initialized = unsafe { component.initialize(host) };
    ensure!(
        initialized == s::kResultOk,
        "VST3 initialize returned {initialized}"
    );
    let result = run(&component);
    let cleanup = accepted(unsafe { component.terminate() }, "terminate");
    result.and(cleanup)
}

fn accepted(code: s::tresult, action: &str) -> Result<()> {
    ensure!(code == s::kResultOk, "VST3 {action} returned {code}");
    Ok(())
}

pub fn render(path: &Path, input: WavInput, output: &Path) -> Result<()> {
    with_factory(path, |factory, host| {
        let count = unsafe { factory.countClasses() };
        ensure!((1..=4096).contains(&count), "Invalid VST3 class count");
        let mut audio = None;
        for index in 0..count {
            let mut class = unsafe { std::mem::zeroed::<s::PClassInfo>() };
            accepted(
                unsafe { factory.getClassInfo(index, &mut class) },
                "getClassInfo",
            )?;
            if text(&class.category) == "Audio Module Class" {
                ensure!(
                    audio.is_none(),
                    "Select a VST3 module with one audio class for this diagnostic"
                );
                audio = Some(class.cid);
            }
        }
        let id = audio.context("VST3 module has no audio class")?;
        with_component(factory, &id, host, |component| {
            render_component(component, input, output)
        })
    })
}

fn render_component(component: &ComPtr<IComponent>, input: WavInput, output: &Path) -> Result<()> {
    use crate::render::{BLOCK, process_wav};
    let processor = component
        .cast::<v::IAudioProcessor>()
        .context("No VST3 audio processor interface")?;
    let audio = v::MediaTypes_::kAudio;
    let in_bus = v::BusDirections_::kInput;
    let out_bus = v::BusDirections_::kOutput;
    ensure!(
        unsafe {
            component.getBusCount(audio, in_bus) == 1 && component.getBusCount(audio, out_bus) == 1
        },
        "This diagnostic requires one stereo input and one stereo output"
    );
    let stereo = v::SpeakerArr::kStereo;
    let (mut input_arrangement, mut output_arrangement) = (stereo, stereo);
    unsafe { processor.setBusArrangements(&mut input_arrangement, 1, &mut output_arrangement, 1) };
    for dir in [in_bus, out_bus] {
        let mut arrangement = 0;
        accepted(
            unsafe { processor.getBusArrangement(dir, 0, &mut arrangement) },
            "getBusArrangement",
        )?;
        ensure!(arrangement == stereo, "VST3 stereo bus negotiation failed");
        accepted(
            unsafe { component.activateBus(audio, dir, 0, 1) },
            "activateBus",
        )?;
    }
    let mode = v::ProcessModes_::kOffline;
    let size = v::SymbolicSampleSizes_::kSample32;
    let rate = f64::from(input.info().sample_rate);
    accepted(
        unsafe { processor.canProcessSampleSize(size) },
        "canProcessSampleSize",
    )?;
    let mut setup = v::ProcessSetup {
        processMode: mode,
        symbolicSampleSize: size,
        maxSamplesPerBlock: BLOCK as i32,
        sampleRate: rate,
    };
    accepted(
        unsafe { processor.setupProcessing(&mut setup) },
        "setupProcessing",
    )?;
    accepted(unsafe { component.setActive(1) }, "setActive true")?;
    let result = (|| {
        accepted(unsafe { processor.setProcessing(1) }, "setProcessing true")?;
        let result = process_wav(input, output, |input, output, len, _| {
            let input_params = ComWrapper::new(crate::vst3_params::Changes::new(0))
                .to_com_ptr::<v::IParameterChanges>()
                .context("Create VST3 input parameter list")?;
            let output_params = ComWrapper::new(crate::vst3_params::Changes::new(len as i32))
                .to_com_ptr::<v::IParameterChanges>()
                .context("Create VST3 output parameter list")?;
            let mut input_ptrs = input.each_mut().map(|channel| channel.as_mut_ptr());
            let mut output_ptrs = output.each_mut().map(|channel| channel.as_mut_ptr());
            let mut ins = v::AudioBusBuffers {
                numChannels: 2,
                silenceFlags: 0,
                __field0: v::AudioBusBuffers__type0 {
                    channelBuffers32: input_ptrs.as_mut_ptr(),
                },
            };
            let mut outs = v::AudioBusBuffers {
                numChannels: 2,
                silenceFlags: 0,
                __field0: v::AudioBusBuffers__type0 {
                    channelBuffers32: output_ptrs.as_mut_ptr(),
                },
            };
            let mut data = v::ProcessData {
                processMode: mode,
                symbolicSampleSize: size,
                numSamples: len as i32,
                numInputs: 1,
                numOutputs: 1,
                inputs: &mut ins,
                outputs: &mut outs,
                inputParameterChanges: input_params.as_ptr(),
                outputParameterChanges: output_params.as_ptr(),
                inputEvents: ptr::null_mut(),
                outputEvents: ptr::null_mut(),
                processContext: ptr::null_mut(),
            };
            // SDK objects and planar buffers live for this synchronous FFI call.
            accepted(unsafe { processor.process(&mut data) }, "process")
        });
        let stopped = accepted(unsafe { processor.setProcessing(0) }, "setProcessing false");
        result.and(stopped)
    })();
    let inactive = accepted(unsafe { component.setActive(0) }, "setActive false");
    result.and(inactive)
}

fn text(bytes: &[c_char]) -> String {
    let bytes: Vec<u8> = bytes
        .iter()
        .take_while(|&&byte| byte != 0)
        .map(|&byte| byte as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
