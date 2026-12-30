//! Process management syscalls
use crate::task::{change_program_brk, exit_current_and_run_next, suspend_current_and_run_next};

#[repr(C)]
#[derive(Debug)]
pub struct TimeVal {
    pub sec: usize,
    pub usec: usize,
}

/// task exits and submit an exit code
pub fn sys_exit(_exit_code: i32) -> ! {
    trace!("kernel: sys_exit");
    exit_current_and_run_next();
    panic!("Unreachable in sys_exit!");
}

/// current task gives up resources for other tasks
pub fn sys_yield() -> isize {
    trace!("kernel: sys_yield");
    suspend_current_and_run_next();
    0
}

/// YOUR JOB: get time with second and microsecond
/// HINT: You might reimplement it with virtual memory management.
/// HINT: What if [`TimeVal`] is splitted by two pages ?
pub fn sys_get_time(_ts: *mut TimeVal, _tz: usize) -> isize {
    crate::task::with_current(|task, _| {
        let memory = &mut task.memory_set;
        let us = crate::timer::get_time_us();
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&(us / 1_000_000).to_ne_bytes());
        bytes[8..].copy_from_slice(&(us % 1_000_000).to_ne_bytes());
        let mut dst = [core::ptr::null_mut(); 16];
        for (i, p) in dst.iter_mut().enumerate() {
            let Some(addr) = memory.user_byte((_ts as usize).saturating_add(i), true) else {
                return -1;
            };
            *p = addr;
        }
        for (p, b) in dst.into_iter().zip(bytes) {
            unsafe {
                p.write(b);
            }
        }
        0
    })
}

/// TODO: Finish sys_trace to pass testcases
/// HINT: You might reimplement it with virtual memory management.
pub fn sys_trace(_trace_request: usize, _id: usize, _data: usize) -> isize {
    crate::task::with_current(|task, index| {
        let (request, id, data) = (_trace_request, _id, _data);
        if request == 2 {
            return task.calls.get(id).map_or(-1, |&count| count as isize);
        }
        if request > 1 {
            return -1;
        }
        let _ = index;
        let Some(ptr) = task.memory_set.user_byte(id, request == 1) else {
            return -1;
        };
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

// YOUR JOB: Implement mmap.
pub fn sys_mmap(_start: usize, _len: usize, _port: usize) -> isize {
    crate::task::with_current(|task, _| {
        let memory = &mut task.memory_set;
        memory.change_mapping(_start, _len, Some(_port))
    })
}

// YOUR JOB: Implement munmap.
pub fn sys_munmap(_start: usize, _len: usize) -> isize {
    crate::task::with_current(|task, _| {
        let memory = &mut task.memory_set;
        memory.change_mapping(_start, _len, None)
    })
}
/// change data segment size
pub fn sys_sbrk(size: i32) -> isize {
    trace!("kernel: sys_sbrk");
    if let Some(old_brk) = change_program_brk(size) {
        old_brk as isize
    } else {
        -1
    }
}
