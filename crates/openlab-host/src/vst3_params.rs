use std::{cell::RefCell, ptr};
use vst3::{
    Class, ComPtr, ComWrapper,
    Steinberg::{
        self as s,
        Vst::{
            IParamValueQueue, IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait,
            ParamID, ParamValue,
        },
    },
};

pub struct Changes {
    queues: RefCell<Vec<(ParamID, ComPtr<IParamValueQueue>)>>,
    frames: i32,
}

impl Changes {
    pub fn new(frames: i32) -> Self {
        Self {
            queues: RefCell::new(Vec::new()),
            frames,
        }
    }
}

struct Queue {
    id: ParamID,
    points: RefCell<Vec<(i32, ParamValue)>>,
    frames: i32,
}

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}
impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> i32 {
        self.queues.borrow().len() as i32
    }

    unsafe fn getParameterData(&self, index: i32) -> *mut IParamValueQueue {
        self.queues
            .borrow()
            .get(index as usize)
            .map_or(ptr::null_mut(), |entry| entry.1.as_ptr())
    }

    unsafe fn addParameterData(
        &self,
        id: *const ParamID,
        index: *mut i32,
    ) -> *mut IParamValueQueue {
        if id.is_null() || index.is_null() || self.frames == 0 {
            return ptr::null_mut();
        }
        // The SDK supplies one readable ID and one writable integer.
        let id = unsafe { id.read() };
        let mut queues = self.queues.borrow_mut();
        let slot = if let Some(slot) = queues.iter().position(|(item, _)| *item == id) {
            slot
        } else {
            if queues.len() >= 1024 {
                return ptr::null_mut();
            }
            let queue = Queue {
                id,
                points: RefCell::new(Vec::new()),
                frames: self.frames,
            };
            let Some(queue) = ComWrapper::new(queue).to_com_ptr::<IParamValueQueue>() else {
                return ptr::null_mut();
            };
            let slot = queues.len();
            queues.push((id, queue));
            slot
        };
        unsafe { index.write(slot as i32) };
        queues[slot].1.as_ptr()
    }
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id
    }

    unsafe fn getPointCount(&self) -> i32 {
        self.points.borrow().len() as i32
    }

    unsafe fn getPoint(&self, i: i32, offset: *mut i32, value: *mut ParamValue) -> s::tresult {
        let Some(&(frame, level)) = self.points.borrow().get(i as usize) else {
            return s::kInvalidArgument;
        };
        if offset.is_null() || value.is_null() {
            return s::kInvalidArgument;
        }
        unsafe {
            offset.write(frame);
            value.write(level);
        }
        s::kResultOk
    }

    unsafe fn addPoint(&self, offset: i32, value: ParamValue, index: *mut i32) -> s::tresult {
        if index.is_null() || !(0..self.frames).contains(&offset) || !(0.0..=1.0).contains(&value) {
            return s::kInvalidArgument;
        }
        let mut points = self.points.borrow_mut();
        let slot = match points.binary_search_by_key(&offset, |item| item.0) {
            Ok(i) => {
                points[i].1 = value;
                i
            }
            Err(i) => {
                points.insert(i, (offset, value));
                i
            }
        };
        unsafe { index.write(slot as i32) };
        s::kResultOk
    }
}
