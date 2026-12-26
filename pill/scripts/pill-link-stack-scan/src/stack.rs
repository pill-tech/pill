//! Painting the stack below a call, and reading it back after.

use std::arch::asm;

/// How much of the stack is painted and read.
pub const REGION: usize = 1 << 20;
const PAINT: u64 = 0xA5A5_A5A5_A5A5_A5A5;

/// The stack below the scanned call, deepest byte first.
pub struct Shot(pub Vec<u8>);

impl Shot {
    /// How deep the call wrote.
    pub fn touched(&self) -> usize {
        self.0.len() - self.0.iter().position(|b| *b != PAINT as u8).unwrap_or(self.0.len())
    }

    /// The most zeros in a row: how much of a wipe is still there. The paint
    /// is not zero, so stack that was never used does not count.
    pub fn zeros(&self) -> usize {
        self.0.split(|b| *b != 0).map(<[u8]>::len).max().unwrap_or(0)
    }
}

/// Runs `case`, and answers what it left below this frame. The caller needs
/// more than [`REGION`] of mapped stack left.
///
/// Painting and reading are assembly that calls nothing, whatever the
/// opt-level: a call would write over what is to be read.
#[inline(never)]
pub fn scan(mut case: impl FnMut()) -> Shot {
    let case: &mut dyn FnMut() = &mut case;
    let mut shot = vec![0u64; REGION / 8];
    let to = shot.as_mut_ptr();
    // SAFETY: all of it is below the stack pointer, where nothing lives
    // (without `nostack`, the compiler keeps nothing in the red zone), and
    // mapped, as the caller promises.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!(
            "mov rdi, rsp", "sub rdi, {region}", "rep stosq",
            region = const REGION, inout("rcx") REGION / 8 => _, out("rdi") _, in("rax") PAINT,
        );
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!(
            "sub {p}, sp, {p}", "2:", "str {paint}, [{p}], #8", "subs {n}, {n}, #1", "b.ne 2b",
            p = inout(reg) REGION => _, n = inout(reg) REGION / 8 => _, paint = in(reg) PAINT,
        );
    }
    std::hint::black_box(case)();
    // SAFETY: as above; `to` has room for REGION bytes.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!(
            "mov rsi, rsp", "sub rsi, {region}", "rep movsq",
            region = const REGION, inout("rcx") REGION / 8 => _, out("rsi") _, inout("rdi") to => _,
        );
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!(
            "sub {p}, sp, {p}", "2:", "ldr {t}, [{p}], #8", "str {t}, [{to}], #8", "subs {n}, {n}, #1", "b.ne 2b",
            p = inout(reg) REGION => _, n = inout(reg) REGION / 8 => _, to = inout(reg) to => _, t = out(reg) _,
        );
    }
    Shot(shot.iter().flat_map(|word| word.to_ne_bytes()).collect())
}
