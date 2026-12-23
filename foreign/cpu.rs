//! Stops at the start, with a reason, on a CPU that can't run what Rattle
//! compiles. Without this the program would end with an illegal instruction.
//! Only Rattle's build has it, since Cargo's runs on every x86-64 CPU.

unsafe extern "C" {
    fn write(descriptor: i32, bytes: *const u8, length: usize) -> isize;
    fn _exit(status: i32) -> !;
}

const REASON: &str = "This build needs a CPU with AVX2, BMI and FMA \
    (Intel Haswell, AMD Zen or newer). Use the one built with Cargo instead.\n";

extern "C" fn check() {
    let is_able = is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("lzcnt")
        && is_x86_feature_detected!("movbe")
        && is_x86_feature_detected!("popcnt");
    if !is_able {
        // SAFETY: the pointer and the length describe one live string.
        unsafe {
            write(2, REASON.as_ptr(), REASON.len());
            _exit(1)
        }
    }
}

// libc calls what is in this section before `main`, and so before any code
// that Rattle compiled.
#[used]
#[unsafe(link_section = ".init_array")]
static CHECK: extern "C" fn() = check;
