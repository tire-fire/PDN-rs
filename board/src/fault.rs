use core::sync::atomic::{AtomicBool, Ordering};
use pdn_link::crash::Fault;
pub static STARTED: AtomicBool = AtomicBool::new(false);
static CAPTURING: AtomicBool = AtomicBool::new(false);
// An all-integer representation is valid for any retained contents.
#[unsafe(link_section = ".rtc_fast.persistent")]
static mut SAVED: Fault = Fault {
    pc: 0,
    cause: 0,
    task: [0; 16],
    uptime: 0,
    check: 0,
};
pub fn take() -> Fault {
    // Called once before the scheduler starts.
    unsafe {
        let p = core::ptr::addr_of_mut!(SAVED);
        let old = p.read_volatile();
        p.write_volatile(Fault::default());
        old
    }
}
pub fn reset(pc: u32, cause: Option<u32>) -> ! {
    if !CAPTURING.swap(true, Ordering::SeqCst) {
        let up = STARTED.load(Ordering::Acquire);
        let task = if up {
            esp_rtos::CurrentThreadHandle::get()
                .name()
                .unwrap_or("unnamed")
        } else {
            "startup"
        };
        let f = Fault::capture(pc, cause, task, if up { super::millis() } else { 0 });
        // Terminal path, only one writer may claim the record.
        unsafe { core::ptr::addr_of_mut!(SAVED).write_volatile(f) };
    }
    esp_hal::system::software_reset()
}
// Same ABI as the Xtensa exception entry supplied by esp-hal.
#[unsafe(no_mangle)]
unsafe extern "C" fn __user_exception(_cause: u32, frame: &esp_hal::trapframe::TrapFrame) -> ! {
    reset(frame.PC, Some(frame.EXCCAUSE))
}
