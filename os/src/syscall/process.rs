//! Process management syscalls
use crate::{
    task::{exit_current_and_run_next, suspend_current_and_run_next},
    timer::get_time_us,
};

#[repr(C)]
#[derive(Debug)]
pub struct TimeVal {
    pub sec: usize,
    pub usec: usize,
}

/// task exits and submit an exit code
pub fn sys_exit(exit_code: i32) -> ! {
    trace!("[kernel] Application exited with code {}", exit_code);
    exit_current_and_run_next();
    panic!("Unreachable in sys_exit!");
}

/// current task gives up resources for other tasks
pub fn sys_yield() -> isize {
    trace!("kernel: sys_yield");
    suspend_current_and_run_next();
    0
}

/// get time with second and microsecond
pub fn sys_get_time(ts: *mut TimeVal, _tz: usize) -> isize {
    trace!("kernel: sys_get_time");
    let us = get_time_us();
    unsafe {
        *ts = TimeVal {
            sec: us / 1_000_000,
            usec: us % 1_000_000,
        };
    }
    0
}

// TODO: implement the syscall
pub fn sys_trace(_trace_request: usize, _id: usize, _data: usize) -> isize {
    crate::task::with_current(|task, index| {
        let (request, id, data) = (_trace_request, _id, _data);
        if request == 2 {
            return task.calls.get(id).map_or(-1, |&count| count as isize);
        }
        if request > 1 {
            return -1;
        }
        if !crate::loader::app_byte(index, id) {
            return -1;
        }
        let ptr = id as *mut u8;
        // The address belongs to the current task and has the required access.
        unsafe {
            if request == 0 {
                ptr.read_volatile() as isize
            } else {
                ptr.write_volatile(data as u8);
                0
            }
        }
    })
}
