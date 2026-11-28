use anyhow::{Context, Result, ensure};
use libloading::os::windows::Library;
use std::{ffi::c_char, path::Path, ptr};
use vst3::{
    Class, ComPtr, ComWrapper, Interface,
    Steinberg::{
        self as s, IPluginBaseTrait, IPluginFactory2Trait, IPluginFactory3Trait,
        IPluginFactoryTrait,
        Vst::{IComponent, IHostApplication, IHostApplicationTrait, String128},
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
    let library = super::library(path)?;
    // The worker validated the PE header and loads only explicitly selected modules.
    let factory = unsafe { library.get::<GetFactory>(b"GetPluginFactory\0") }
        .context("Missing VST3 GetPluginFactory")?;
    if let Ok(init) = unsafe { library.get::<ModuleLifecycle>(b"InitDll\0") } {
        ensure!(unsafe { init() }, "VST3 InitDll rejected initialization");
    }
    let result = inspect_factory(&factory);
    let exited = exit_module(&library);
    result.and(exited)
}

fn exit_module(library: &Library) -> Result<()> {
    if let Ok(exit) = unsafe { library.get::<ModuleLifecycle>(b"ExitDll\0") } {
        ensure!(unsafe { exit() }, "VST3 ExitDll returned failure");
    }
    Ok(())
}

fn inspect_factory(get_factory: &GetFactory) -> Result<()> {
    // All COM objects are dropped before ExitDll, with the host context alive until then.
    let host = ComWrapper::new(Host)
        .to_com_ptr::<IHostApplication>()
        .context("No host context")?;
    let host_context = host.as_ptr().cast::<s::FUnknown>();
    let factory =
        unsafe { ComPtr::from_raw(get_factory()) }.context("VST3 factory returned null")?;
    if let Some(factory3) = factory.cast::<s::IPluginFactory3>() {
        unsafe { factory3.setHostContext(host_context) };
    }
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
        match instantiate(&factory, &class.cid, host_context) {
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

fn instantiate(
    factory: &ComPtr<s::IPluginFactory>,
    id: &s::TUID,
    host: *mut s::FUnknown,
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
    let terminated = unsafe { component.terminate() };
    ensure!(
        terminated == s::kResultOk,
        "VST3 terminate returned {terminated}"
    );
    Ok(())
}

fn text(bytes: &[c_char]) -> String {
    let bytes: Vec<u8> = bytes
        .iter()
        .take_while(|&&byte| byte != 0)
        .map(|&byte| byte as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
