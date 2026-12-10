//! Instructions of the console's processor that the host's may lack, done in
//! software.
//!
//! The title was compiled for the console's processor (Zen 2) and uses some
//! of its instructions that other processors do not have: `clzero`, `rdpru`,
//! `monitorx` and `mwaitx`, SSE4a's `extrq` and `insertq`, and `rdpid` and
//! `clwb`, which older processors lack. On a host without one, the
//! instruction raises an illegal-instruction exception; [`emulate`], called
//! by the crate's vectored handler on the faulting thread, does its work on
//! the thread's context and steps over it. Everything else is left to the
//! caller (`ud2`, the title's own trap, among it).
//!
//! The handler runs very often: the title zeroes memory with a `clzero` loop
//! all through a frame, one exception per 64-byte line. So that loop is
//! recognised and done whole in one exception, and Windows is asked as little
//! as possible. Whether memory may be written is asked once per region and
//! remembered per thread ([`Regions`]): a `VirtualQuery` walks the pages of
//! the region it answers for and takes milliseconds in the title's large
//! heaps. Whether the page after the faulting instruction's may be read, once
//! per instruction address ([`Answers`]). Nothing on the path of every
//! exception allocates or blocks.
//!
//! The decoding, the bit-field arithmetic and the loop's arithmetic touch no
//! Windows interface; the rest is compiled for Windows only.

use std::sync::atomic::AtomicU32;
use iced_x86::{Code, Decoder, DecoderError, DecoderOptions, OpKind, Register};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
#[cfg(windows)]
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, FlushInstructionCache, M128A};
#[cfg(windows)]
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOCACHE, PAGE_READONLY, PAGE_READWRITE,
    PAGE_WRITECOMBINE, PAGE_WRITECOPY, VirtualProtect, VirtualQuery,
};
#[cfg(windows)]
use windows_sys::Win32::System::Performance::QueryPerformanceCounter;
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessorNumber};

/// The host's page size: the faulting instruction's page is readable, the
/// next one need not be.
const PAGE: u64 = 0x1000;
/// The line `clzero` zeroes.
const LINE: u64 = 64;
/// The bytes decoded at `Rip`: the zeroing loop's four instructions at their
/// longest (15 bytes each).
const WINDOW: usize = 64;
/// The most bytes one exception zeroes in a loop; the loop resumes with the
/// next exception.
const ZERO_BUDGET: u64 = 1 << 30;
/// The answers a remembered region gives before it is forgotten, so that a
/// region freed or protected meanwhile does not stay writable for long. Was
/// 4096; 65 536 asks Windows 16 times less (a `VirtualQuery` takes
/// milliseconds in the title's large heaps) and the memory is still checked
/// again every few thousand frames at most. `LARP_CLZERO_REGION_USES`
/// changes it (0 or anything that is not a number: this value).
const REGION_USES: u32 = 65_536;
/// The variable that changes [`REGION_USES`].
const REGION_USES_VAR: &str = "LARP_CLZERO_REGION_USES";
/// The answers a remembered region gives, as set by [`configure`]; read on
/// the path of every exception, so it is an atomic and never the environment.
static REGION_USES_SET: AtomicU32 = AtomicU32::new(REGION_USES);

/// The answers a region gives for the variable's text: the default for
/// nothing, zero, or what is not a number.
fn parse_region_uses(text: Option<&str>) -> u32 {
    match text.and_then(|t| t.trim().parse::<u32>().ok()) {
        Some(n) if n > 0 => n,
        _ => REGION_USES,
    }
}

/// Reads `LARP_CLZERO_REGION_USES` once; called before the handler is
/// installed, because the handler itself must not read the environment.
pub(crate) fn configure() {
    let value = std::env::var(REGION_USES_VAR).ok();
    let uses = parse_region_uses(value.as_deref());
    REGION_USES_SET.store(uses, Relaxed);
    if uses != REGION_USES {
        tracing::info!(uses, "clzero emulation: a remembered memory region answers {uses} times before Windows is asked again ({REGION_USES_VAR})");
    }
}
/// The lengths a `clwb` with a memory operand can have.
const CLWB_LEN: std::ops::RangeInclusive<u64> = 4..=15;
/// The bytes left in the faulting instruction's page from which the caller
/// tells a `clwb` (it reads no further than the page).
const CALLER_READS: u64 = 15;
/// The emulated count from which every power of two is reported.
const REPORT_FROM: u64 = 1 << 16;

/// The arithmetic flags in RFLAGS.
const CF: u32 = 1 << 0;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const ARITHMETIC: u32 = CF | PF | AF | ZF | SF | OF;

/// The instructions handled, by what they do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    /// `clzero`; with an address-size prefix the address is EAX.
    Clzero {
        addr32: bool,
    },
    /// The title's zeroing loop at `Rip`: `clzero` (64-bit address), `add rax,
    /// 40h`, `cmp rax, limit`, `jb` back to the `clzero`. `limit` is a general
    /// register's number.
    ZeroLoop {
        limit: usize,
    },
    Rdpru,
    /// `rdpid`, into the general register of this number.
    Rdpid {
        reg: usize,
    },
    Monitorx,
    Mwaitx,
    /// `clwb`. `plain`: encoded as the caller's own handling knows it (`66`,
    /// a REX prefix or none, `0F AE`).
    Clwb {
        plain: bool,
    },
    /// SSE4a `extrq` on XMM register `dst`.
    Extrq {
        dst: usize,
        field: Field,
    },
    /// SSE4a `insertq` of XMM register `src`'s low bits into `dst`.
    Insertq {
        dst: usize,
        src: usize,
        field: Field,
    },
    /// A short jump where an instruction faulted: another thread put it over
    /// a `clwb` ([`jump_over`]) after this one faulted on it, so the thread
    /// resumes at the same address. Only the jump that function writes
    /// counts: two bytes, to the end of an instruction a `clwb` can be.
    Replaced,
}

/// Where an `extrq` or `insertq` takes its field's length and index from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    /// The two immediates, length first.
    Immediate { len: u8, index: u8 },
    /// The source register: its low quadword for `extrq`, its high one for
    /// `insertq` (see [`field_of`]).
    Register(usize),
}

impl Op {
    /// The name in the log, and the bit that says it was logged once.
    fn kind(self) -> (&'static str, u32) {
        match self {
            Op::Clzero { .. } => ("clzero", 1 << 0),
            Op::ZeroLoop { .. } => ("clzero loop", 1 << 1),
            Op::Rdpru => ("rdpru", 1 << 2),
            Op::Rdpid { .. } => ("rdpid", 1 << 3),
            Op::Monitorx => ("monitorx", 1 << 4),
            Op::Mwaitx => ("mwaitx", 1 << 5),
            Op::Clwb { .. } => ("clwb", 1 << 6),
            Op::Extrq { .. } => ("extrq", 1 << 7),
            Op::Insertq { .. } => ("insertq", 1 << 8),
            Op::Replaced => ("replaced clwb", 1 << 9),
        }
    }
}

/// What the bytes at an address are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Decoded {
    /// None: nothing of this module's.
    op: Option<Op>,
    /// The address after the instruction, or after the loop's `jb`.
    next: u64,
    /// The bytes ended before the answer was certain: the instruction at
    /// the address, or the loop that may follow a `clzero`, runs past them.
    short: bool,
}

/// What the bytes at `ip` are, decoded in 64-bit mode.
fn classify(bytes: &[u8], ip: u64) -> Decoded {
    let mut decoder = Decoder::with_ip(64, bytes, ip, DecoderOptions::NONE);
    let ins = decoder.decode();
    let short = decoder.last_error() == DecoderError::NoMoreBytes;
    let next = ins.next_ip();
    let xmm = |i: u32| xmm_number(ins.op_register(i));
    let op = match ins.code() {
        Code::Clzeroq => match zero_loop(&mut decoder, ip) {
            Tail::Loop { limit, end } => {
                return Decoded {
                    op: Some(Op::ZeroLoop { limit }),
                    next: end,
                    short: false,
                };
            }
            Tail::Not => Some(Op::Clzero { addr32: false }),
            Tail::Short => {
                return Decoded {
                    op: Some(Op::Clzero { addr32: false }),
                    next,
                    short: true,
                };
            }
        },
        Code::Clzerod => Some(Op::Clzero { addr32: true }),
        Code::Rdpru => Some(Op::Rdpru),
        Code::Rdpid_r64 => gpr_number(ins.op0_register()).map(|reg| Op::Rdpid { reg }),
        Code::Monitorxq | Code::Monitorxd => Some(Op::Monitorx),
        Code::Mwaitx => Some(Op::Mwaitx),
        Code::Clwb_m8 if ins.op0_kind() == OpKind::Memory => Some(Op::Clwb {
            plain: matches!(
                bytes,
                [0x66, 0x0f, 0xae, ..] | [0x66, 0x40..=0x4f, 0x0f, 0xae, ..]
            ),
        }),
        Code::Extrq_xmm_imm8_imm8 => xmm(0).map(|dst| Op::Extrq {
            dst,
            field: Field::Immediate {
                len: ins.immediate8(),
                index: ins.immediate8_2nd(),
            },
        }),
        Code::Extrq_xmm_xmm => match (xmm(0), xmm(1)) {
            (Some(dst), Some(src)) => Some(Op::Extrq {
                dst,
                field: Field::Register(src),
            }),
            _ => None,
        },
        Code::Insertq_xmm_xmm_imm8_imm8 => match (xmm(0), xmm(1)) {
            (Some(dst), Some(src)) => Some(Op::Insertq {
                dst,
                src,
                field: Field::Immediate {
                    len: ins.immediate8(),
                    index: ins.immediate8_2nd(),
                },
            }),
            _ => None,
        },
        Code::Insertq_xmm_xmm => match (xmm(0), xmm(1)) {
            (Some(dst), Some(src)) => Some(Op::Insertq {
                dst,
                src,
                field: Field::Register(src),
            }),
            _ => None,
        },
        Code::Jmp_rel8_64
            if ins.len() == 2 && CLWB_LEN.contains(&ins.near_branch_target().wrapping_sub(ip)) =>
        {
            Some(Op::Replaced)
        }
        _ => None,
    };
    Decoded { op, next, short }
}

/// What follows a `clzero`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tail {
    /// The zeroing loop, with its limit register's number and the address
    /// after its `jb`.
    Loop {
        limit: usize,
        end: u64,
    },
    Not,
    /// The bytes end before the loop could be told from other code.
    Short,
}

/// Whether the instructions after the `clzero` at `at` (the decoder is past
/// it) are the rest of the zeroing loop.
fn zero_loop(decoder: &mut Decoder<'_>, at: u64) -> Tail {
    // Each step decodes one instruction and checks it; the bytes running out
    // at any step leave the answer open.
    let mut next = || {
        let ins = decoder.decode();
        (decoder.last_error() != DecoderError::NoMoreBytes).then_some(ins)
    };
    let Some(add) = next() else {
        return Tail::Short;
    };
    let adds = matches!(
        add.code(),
        Code::Add_rm64_imm8 | Code::Add_rm64_imm32 | Code::Add_RAX_imm32
    ) && add.op0_kind() == OpKind::Register
        && add.op0_register() == Register::RAX
        && add.try_immediate(1).is_ok_and(|v| v == LINE);
    if !adds {
        return Tail::Not;
    }
    let Some(cmp) = next() else {
        return Tail::Short;
    };
    let limit = match cmp.code() {
        Code::Cmp_rm64_r64 | Code::Cmp_r64_rm64
            if cmp.op0_kind() == OpKind::Register
                && cmp.op1_kind() == OpKind::Register
                && cmp.op0_register() == Register::RAX
                && cmp.op1_register() != Register::RAX =>
        {
            gpr_number(cmp.op1_register())
        }
        _ => None,
    };
    let Some(limit) = limit else { return Tail::Not };
    let Some(jb) = next() else { return Tail::Short };
    if matches!(jb.code(), Code::Jb_rel8_64 | Code::Jb_rel32_64) && jb.near_branch_target() == at {
        Tail::Loop {
            limit,
            end: jb.next_ip(),
        }
    } else {
        Tail::Not
    }
}

/// A 64-bit general register's number in the encoding (RAX 0 to R15 15).
fn gpr_number(reg: Register) -> Option<usize> {
    reg.is_gpr64().then(|| reg.number())
}

/// An XMM register's number, for the 16 a context holds.
fn xmm_number(reg: Register) -> Option<usize> {
    (reg.is_xmm() && reg.number() < 16).then(|| reg.number())
}

/// The mask of a field of this length (six bits; 0 means 64).
fn field_mask(len: u8) -> u64 {
    match len & 63 {
        0 => u64::MAX,
        n => (1 << n) - 1,
    }
}

/// `extrq`: the field of `value` at `index`, moved down to bit 0 and
/// zero-extended. A field that runs past bit 63 gives the bits up to 63.
fn extrq(value: u64, len: u8, index: u8) -> u64 {
    (value >> (index & 63)) & field_mask(len)
}

/// `insertq`: `dst` with its field at `index` replaced by the low bits of
/// `src`. The bits of a field that would run past bit 63 are dropped.
fn insertq(dst: u64, src: u64, len: u8, index: u8) -> u64 {
    let mask = field_mask(len);
    let at = index & 63;
    (dst & !(mask << at)) | ((src & mask) << at)
}

/// A field's length and index as a register holds them: bits 5:0 and 13:8
/// of the quadword (`extrq`'s source's low one, `insertq`'s source's high
/// one).
fn field_of(control: u64) -> (u8, u8) {
    ((control & 63) as u8, ((control >> 8) & 63) as u8)
}

/// The arithmetic flags of `cmp a, b` (of `a - b`).
fn cmp_flags(a: u64, b: u64) -> u32 {
    let r = a.wrapping_sub(b);
    let mut flags = 0;
    if a < b {
        flags |= CF;
    }
    if (r as u8).count_ones().is_multiple_of(2) {
        flags |= PF;
    }
    if (a ^ b ^ r) & 0x10 != 0 {
        flags |= AF;
    }
    if r == 0 {
        flags |= ZF;
    }
    if r >> 63 != 0 {
        flags |= SF;
    }
    if ((a ^ b) & (a ^ r)) >> 63 != 0 {
        flags |= OF;
    }
    flags
}

/// A stretch of the zeroing loop's iterations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Run {
    /// Iterations run, 1 or more.
    iterations: u64,
    /// RAX after them.
    rax: u64,
    /// The arithmetic flags of the last one's `cmp`.
    flags: u32,
    /// That `cmp` found RAX below the limit: the loop goes on.
    more: bool,
}

/// The loop's next iterations from `rax`, `max` (1 or more) at most, as the
/// processor runs them: iteration k zeroes the line of `rax + 64k`, then
/// compares `rax + 64(k + 1)` with `limit`, going on while it is below. The
/// lines zeroed are the `iterations` lines from `rax`'s.
fn zero_loop_run(rax: u64, limit: u64, max: u64) -> Run {
    let start = u128::from(rax);
    let line = u128::from(LINE);
    // The iteration whose `cmp` first finds RAX not below, counted without
    // wrapping. RAX cannot wrap before it (a wrap passes every limit), only
    // at it: then the wrapped value is compared, as the processor does, and
    // the loop may go on from there.
    let until_end = (u128::from(limit).saturating_sub(start))
        .div_ceil(line)
        .max(1);
    let iterations = until_end.min(u128::from(max.max(1)));
    let after = (start + line * iterations) as u64;
    Run {
        iterations: iterations as u64,
        rax: after,
        flags: cmp_flags(after, limit),
        more: after < limit,
    }
}

/// Writable regions Windows named, remembered by a thread.
#[derive(Debug, Clone, Copy)]
struct Regions {
    /// Start, end, answers left (0: the slot is empty).
    slots: [(u64, u64, u32); 4],
    /// The slot the next region takes.
    next: usize,
}

impl Regions {
    const EMPTY: Regions = Regions {
        slots: [(0, 0, 0); 4],
        next: 0,
    };

    /// The end of a remembered region that holds `at`; each answer is one of
    /// the region's allowance (see [`REGION_USES`]).
    fn find(&mut self, at: u64) -> Option<u64> {
        let slot = self
            .slots
            .iter_mut()
            .find(|(start, end, uses)| *uses > 0 && *start <= at && at < *end)?;
        slot.2 -= 1;
        Some(slot.1)
    }

    fn remember(&mut self, start: u64, end: u64, uses: u32) {
        let i = self
            .slots
            .iter()
            .position(|s| s.2 == 0)
            .unwrap_or(self.next % self.slots.len());
        if let Some(slot) = self.slots.get_mut(i) {
            *slot = (start, end, uses);
        }
        self.next = (i + 1) % self.slots.len();
    }
}

/// Answers Windows gave a thread about the page after an instruction's: the
/// instruction's address, and whether that page is readable.
#[derive(Debug, Clone, Copy)]
struct Answers {
    slots: [Option<(u64, bool)>; 4],
    next: usize,
}

impl Answers {
    const EMPTY: Answers = Answers {
        slots: [None; 4],
        next: 0,
    };

    fn get(&self, at: u64) -> Option<bool> {
        self.slots
            .iter()
            .flatten()
            .find(|(a, _)| *a == at)
            .map(|(_, readable)| *readable)
    }

    fn put(&mut self, at: u64, readable: bool) {
        let i = self.next % self.slots.len();
        if let Some(slot) = self.slots.get_mut(i) {
            *slot = Some((at, readable));
        }
        self.next = (i + 1) % self.slots.len();
    }
}

#[cfg(windows)]
thread_local! {
    static REGIONS: std::cell::Cell<Regions> = const { std::cell::Cell::new(Regions::EMPTY) };
    static ANSWERS: std::cell::Cell<Answers> = const { std::cell::Cell::new(Answers::EMPTY) };
}

/// Exceptions handled (diagnostics).
#[cfg(windows)]
static EMULATED: AtomicU64 = AtomicU64::new(0);
/// Questions to Windows about memory (diagnostics).
#[cfg(windows)]
static QUERIES: AtomicU64 = AtomicU64::new(0);
/// Bytes the zeroing loops zeroed (diagnostics).
#[cfg(windows)]
static ZEROED: AtomicU64 = AtomicU64::new(0);
/// The kinds of [`Op`] logged once, by [`Op::kind`]'s bits.
#[cfg(windows)]
static LOGGED: AtomicU32 = AtomicU32::new(0);
/// A thread is replacing a `clwb` (see [`jump_over`]).
#[cfg(windows)]
static REPLACING: AtomicBool = AtomicBool::new(false);

/// Does the work of the instruction at `ctx.Rip` if it is one the console's
/// processor has and this one may lack. Returns -1
/// (`EXCEPTION_CONTINUE_EXECUTION`) when it did, `ctx` then holding the
/// state the instruction would have left; 0 when it did not, `ctx`
/// unchanged.
///
/// # Safety
/// `ctx` is the faulting thread's context, from the exception being dispatched.
#[cfg(windows)]
pub(crate) unsafe fn emulate(ctx: &mut CONTEXT) -> i32 {
    let rip = ctx.Rip;
    let mut bytes = [0u8; WINDOW];
    let room = (PAGE - (rip & (PAGE - 1))).min(WINDOW as u64) as usize;
    // SAFETY: `room` bytes from `Rip` stay inside its page, which the
    // processor fetched the instruction from.
    unsafe { std::ptr::copy_nonoverlapping(rip as *const u8, bytes.as_mut_ptr(), room) };
    let mut decoded = classify(bytes.get(..room).unwrap_or(&[]), rip);
    if decoded.short && room < WINDOW && next_page_readable(rip) {
        // SAFETY: the rest of the window lies in the page after `Rip`'s,
        // which Windows said is readable.
        unsafe { std::ptr::copy_nonoverlapping(rip as *const u8, bytes.as_mut_ptr(), WINDOW) };
        decoded = classify(&bytes, rip);
    }
    let Some(op) = decoded.op else { return 0 };
    // SAFETY: forwarded from the caller.
    if !unsafe { apply(ctx, op, decoded.next) } {
        return 0;
    }
    let (name, bit) = op.kind();
    if LOGGED.fetch_or(bit, Relaxed) & bit == 0 {
        tracing::debug!(
            at = format_args!("{rip:#x}"),
            "console instruction: emulating {name}"
        );
    }
    let count = EMULATED.fetch_add(1, Relaxed) + 1;
    if count >= REPORT_FROM && count.is_power_of_two() {
        tracing::debug!(
            emulated = count,
            memory_queries = QUERIES.load(Relaxed),
            zeroed_mib = ZEROED.load(Relaxed) >> 20,
            "console instructions"
        );
    }
    -1
}

/// Does `op`'s work on `ctx`, `next` the address after it. False when it
/// cannot be done (memory that may not be written), `ctx` then unchanged.
///
/// # Safety
/// As [`emulate`].
#[cfg(windows)]
unsafe fn apply(ctx: &mut CONTEXT, op: Op, next: u64) -> bool {
    match op {
        Op::Clzero { addr32 } => {
            let address = if addr32 {
                ctx.Rax & 0xffff_ffff
            } else {
                ctx.Rax
            };
            let line = address & !(LINE - 1);
            if writable_end(line).is_none() {
                return false;
            }
            // SAFETY: the line lies in a region Windows said is writable
            // (lines are aligned, regions are whole pages).
            unsafe { std::ptr::write_bytes(line as *mut u8, 0, LINE as usize) };
        }
        Op::ZeroLoop { limit } => {
            let Some(limit) = gpr(ctx, limit).map(|r| *r) else {
                return false;
            };
            // SAFETY: forwarded from the caller.
            return unsafe { zero(ctx, limit, next) };
        }
        Op::Rdpru => {
            // MPERF and APERF; any other register reads as zero.
            let value = if ctx.Rcx as u32 <= 1 {
                let mut count = 0i64;
                // SAFETY: writes the counter to a local.
                unsafe { QueryPerformanceCounter(&mut count) };
                count as u64
            } else {
                0
            };
            ctx.Rax = value & 0xffff_ffff;
            ctx.Rdx = value >> 32;
        }
        Op::Rdpid { reg } => {
            // SAFETY: no arguments; reads the thread's processor number.
            let processor = unsafe { GetCurrentProcessorNumber() };
            let Some(r) = gpr(ctx, reg) else { return false };
            *r = u64::from(processor);
        }
        Op::Monitorx => {}
        Op::Mwaitx => std::hint::spin_loop(),
        Op::Clwb { plain } => {
            let len = next.saturating_sub(ctx.Rip) as usize;
            // SAFETY: the instruction's bytes, which the processor fetched.
            let replaced = unsafe { jump_over(ctx.Rip, len) };
            // One that stays faults at every execution, and the title
            // writes whole buffers back with a loop of them: the caller
            // does such a loop in one exception, so it is left to the
            // caller wherever the caller knows it: in its plain encoding,
            // with enough of the page left for the caller to read.
            if !replaced && plain && PAGE - (ctx.Rip & (PAGE - 1)) >= CALLER_READS {
                return false;
            }
        }
        Op::Extrq { dst, field } => {
            // SAFETY: an exception's context carries the XMM registers.
            let xmm = unsafe { &mut ctx.Anonymous.FltSave.XmmRegisters };
            let (len, index) = match field {
                Field::Immediate { len, index } => (len, index),
                Field::Register(src) => match xmm.get(src) {
                    Some(s) => field_of(s.Low),
                    None => return false,
                },
            };
            let Some(d) = xmm.get_mut(dst) else {
                return false;
            };
            *d = M128A {
                Low: extrq(d.Low, len, index),
                High: 0,
            };
        }
        Op::Insertq { dst, src, field } => {
            // SAFETY: as above.
            let xmm = unsafe { &mut ctx.Anonymous.FltSave.XmmRegisters };
            let Some(&s) = xmm.get(src) else { return false };
            let (len, index) = match field {
                Field::Immediate { len, index } => (len, index),
                Field::Register(_) => field_of(s.High as u64),
            };
            let Some(d) = xmm.get_mut(dst) else {
                return false;
            };
            *d = M128A {
                Low: insertq(d.Low, s.Low, len, index),
                High: 0,
            };
        }
        Op::Replaced => return true,
    }
    ctx.Rip = next;
    true
}

/// The zeroing loop at `ctx.Rip`, `end` the address after its `jb`: runs
/// it to its end, region by region, or until a line that may not be written
/// or [`ZERO_BUDGET`]; then `Rip` stays at the `clzero` and the loop goes on
/// from there (with a fault of the processor's own at a line it may not
/// write). False when not even the first line may be written.
///
/// # Safety
/// As [`emulate`].
#[cfg(windows)]
unsafe fn zero(ctx: &mut CONTEXT, limit: u64, end: u64) -> bool {
    let mut rax = ctx.Rax;
    let mut flags = None;
    let mut zeroed = 0u64;
    let mut done = false;
    while zeroed < ZERO_BUDGET {
        let line = rax & !(LINE - 1);
        let Some(region_end) = writable_end(line) else {
            break;
        };
        let fits = region_end.saturating_sub(line) / LINE;
        let run = zero_loop_run(rax, limit, fits.min((ZERO_BUDGET - zeroed) / LINE));
        let bytes = run.iterations * LINE;
        // SAFETY: `run.iterations` lines from `line`'s, which fit in the
        // writable region that holds it.
        unsafe { std::ptr::write_bytes(line as *mut u8, 0, bytes as usize) };
        zeroed += bytes;
        rax = run.rax;
        flags = Some(run.flags);
        if !run.more {
            done = true;
            break;
        }
    }
    let Some(flags) = flags else { return false };
    ZEROED.fetch_add(zeroed, Relaxed);
    ctx.Rax = rax;
    ctx.EFlags = (ctx.EFlags & !ARITHMETIC) | flags;
    if done {
        ctx.Rip = end;
    }
    true
}

/// The general register of this number in `ctx`.
#[cfg(windows)]
fn gpr(ctx: &mut CONTEXT, number: usize) -> Option<&mut u64> {
    Some(match number {
        0 => &mut ctx.Rax,
        1 => &mut ctx.Rcx,
        2 => &mut ctx.Rdx,
        3 => &mut ctx.Rbx,
        4 => &mut ctx.Rsp,
        5 => &mut ctx.Rbp,
        6 => &mut ctx.Rsi,
        7 => &mut ctx.Rdi,
        8 => &mut ctx.R8,
        9 => &mut ctx.R9,
        10 => &mut ctx.R10,
        11 => &mut ctx.R11,
        12 => &mut ctx.R12,
        13 => &mut ctx.R13,
        14 => &mut ctx.R14,
        15 => &mut ctx.R15,
        _ => return None,
    })
}

/// What Windows says of the region that holds `at`.
#[cfg(windows)]
fn query(at: u64) -> Option<MEMORY_BASIC_INFORMATION> {
    QUERIES.fetch_add(1, Relaxed);
    // SAFETY: the structure is plain data, which VirtualQuery fills.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
    // SAFETY: asks about an address, any address, into a local.
    (unsafe { VirtualQuery(at as *const _, &mut info, size) } != 0).then_some(info)
}

/// The end of the writable region that holds `at`, or None if `at` may not
/// be written. Writable: committed, read-write or execute-read-write (a
/// caching modifier aside; a guard page is not). Asks Windows only when the
/// thread remembers no such region.
#[cfg(windows)]
fn writable_end(at: u64) -> Option<u64> {
    let remembered = REGIONS.try_with(|r| {
        let mut regions = r.get();
        let end = regions.find(at);
        r.set(regions);
        end
    });
    if let Ok(Some(end)) = remembered {
        return Some(end);
    }
    let info = query(at)?;
    let protect = info.Protect & !(PAGE_NOCACHE | PAGE_WRITECOMBINE);
    if info.State != MEM_COMMIT || (protect != PAGE_READWRITE && protect != PAGE_EXECUTE_READWRITE)
    {
        return None;
    }
    let start = info.BaseAddress as u64;
    let end = start.saturating_add(info.RegionSize as u64);
    let _ = REGIONS.try_with(|r| {
        let mut regions = r.get();
        regions.remember(start, end, REGION_USES_SET.load(Relaxed));
        r.set(regions);
    });
    Some(end)
}

/// Whether the page after the one holding `rip` is readable, asked once per
/// address and thread.
#[cfg(windows)]
fn next_page_readable(rip: u64) -> bool {
    if let Ok(Some(readable)) = ANSWERS.try_with(|a| a.get().get(rip)) {
        return readable;
    }
    let page = (rip & !(PAGE - 1)).wrapping_add(PAGE);
    let readable = query(page).is_some_and(|info| {
        let readable = [
            PAGE_READONLY,
            PAGE_READWRITE,
            PAGE_WRITECOPY,
            PAGE_EXECUTE_READ,
            PAGE_EXECUTE_READWRITE,
            PAGE_EXECUTE_WRITECOPY,
        ];
        info.State == MEM_COMMIT
            && info.Protect & PAGE_GUARD == 0
            && readable.contains(&(info.Protect & 0xff))
    });
    let _ = ANSWERS.try_with(|a| {
        let mut answers = a.get();
        answers.put(rip, readable);
        a.set(answers);
    });
    readable
}

/// Puts a short jump to the next instruction over the first two bytes of
/// the `len`-byte instruction at `at`, so that a `clwb` there does not fault
/// again. Another thread may be running the same code, so the two bytes
/// change in one atomic store, which it sees whole or not at all (one that
/// faulted before it finds the jump and resumes: [`Op::Replaced`]); that
/// needs them inside one aligned 8-byte word, as they are at seven addresses
/// of eight. One thread replaces at a time, so that each gives the page back
/// the protection it found. False where any of this cannot be had: the
/// instruction is as it was.
///
/// # Safety
/// `len` bytes at `at` are code of the process.
#[cfg(windows)]
unsafe fn jump_over(at: u64, len: usize) -> bool {
    let word = at & !7;
    let shift = 8 * (at - word);
    // `EB rel8`: the displacement counts from the jump's end.
    let Some(Ok(displacement)) = len.checked_sub(2).map(i8::try_from) else {
        return false;
    };
    if shift > 48 {
        return false;
    }
    if REPLACING.swap(true, std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    let jump = (0xeb | u64::from(displacement as u8) << 8) << shift;
    let mask = 0xffff << shift;
    let mut old = 0;
    // SAFETY: an aligned word of code, made writable while it changes and
    // given its protection back; the store is atomic, so a thread running
    // the code sees the old instruction or the jump.
    let replaced = unsafe {
        let writable = VirtualProtect(word as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old) != 0;
        if writable {
            let cell = AtomicU64::from_ptr(word as *mut u64);
            let _ = cell.fetch_update(Relaxed, Relaxed, |v| Some((v & !mask) | jump));
            VirtualProtect(word as *const _, 8, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), at as *const _, 2);
        }
        writable
    };
    REPLACING.store(false, std::sync::atomic::Ordering::Release);
    replaced
}

// ---- Load-time patch of the `clzero` zeroing loops ------------------------
//
// Ported from skuza-oss/vodka (GPL-3.0), after larpcity/larp#4648, simplified
// (no counters). On a host without `CLZERO` the loop above costs one
// exception per loop; here the loop is rewritten once, when the image is
// mapped, into a `call` to a small native thunk that does the same on
// aligned addresses, and falls back on the real `clzero` loop (so on the
// emulation above) when the address is not aligned.

/// The variable that turns the patch off (`0`, `off`, `false`, `no`) or on.
const PATCH_VAR: &str = "LARP_CLZERO_PATCH";
/// The section characteristic of executable code.
#[cfg(windows)]
const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
/// The bytes one thunk takes (one per limit register in a page).
const ZERO_THUNK_SIZE: usize = 128;

/// Whether the patch is on for the variable's text: on unless `0`, `off`,
/// `false` or `no`.
fn parse_patch_flag(text: Option<&str>) -> bool {
    match text.map(str::trim) {
        Some(t) => !(t == "0" || t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("false") || t.eq_ignore_ascii_case("no")),
        None => true,
    }
}

/// Whether the host processor implements AMD's `CLZERO` (CPUID leaf
/// `0x8000_0008`, EBX bit 0).
#[cfg(windows)]
fn host_has_clzero() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: CPUID exists on every x86-64 processor.
        let max_extended = unsafe { std::arch::x86_64::__cpuid(0x8000_0000) }.eax;
        if max_extended < 0x8000_0008 {
            return false;
        }
        // SAFETY: as above, the leaf exists (checked).
        unsafe { std::arch::x86_64::__cpuid(0x8000_0008) }.ebx & 1 != 0
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// `buf` filled with multi-byte no-operations.
fn fill_nops(mut buf: &mut [u8]) {
    const NOPS: [&[u8]; 9] = [
        &[0x90],
        &[0x66, 0x90],
        &[0x0F, 0x1F, 0x00],
        &[0x0F, 0x1F, 0x40, 0x00],
        &[0x0F, 0x1F, 0x44, 0x00, 0x00],
        &[0x66, 0x0F, 0x1F, 0x44, 0x00, 0x00],
        &[0x0F, 0x1F, 0x80, 0x00, 0x00, 0x00, 0x00],
        &[0x0F, 0x1F, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00],
        &[0x66, 0x0F, 0x1F, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00],
    ];
    while !buf.is_empty() {
        let n = buf.len().min(NOPS.len());
        buf[..n].copy_from_slice(NOPS[n - 1]);
        buf = &mut buf[n..];
    }
}

/// The thunk for the loop whose limit is in general register `limit`
/// (1 to 15, not 4): leaf code that changes only RAX and the flags, as the
/// loop does. At an address aligned to the line it zeroes eight words per
/// line; at any other it runs the loop with the real `clzero` (which the
/// handler emulates).
fn build_zero_loop_thunk(limit: u8) -> Vec<u8> {
    debug_assert!(limit != 0 && limit != 4 && limit < 16);
    let cmp_rex = 0x48u8 | ((limit >> 3) << 2);
    let cmp_modrm = 0xC0u8 | ((limit & 7) << 3);
    let mut code = Vec::with_capacity(112);
    // test al, 3Fh ; jnz unaligned
    code.extend_from_slice(&[0xA8, 0x3F, 0x75, 0x00]);
    let jnz_disp_at = code.len() - 1;
    let aligned = code.len();
    // mov qword [rax], 0 ; mov qword [rax+8..56], 0
    code.extend_from_slice(&[0x48, 0xC7, 0x00, 0, 0, 0, 0]);
    for offset in [8u8, 16, 24, 32, 40, 48, 56] {
        code.extend_from_slice(&[0x48, 0xC7, 0x40, offset, 0, 0, 0, 0]);
    }
    // add rax, 40h ; cmp rax, limit ; jb aligned ; ret
    code.extend_from_slice(&[0x48, 0x83, 0xC0, 0x40]);
    code.extend_from_slice(&[cmp_rex, 0x39, cmp_modrm]);
    let back = aligned as isize - (code.len() as isize + 2);
    code.extend_from_slice(&[0x72, back as i8 as u8]);
    code.push(0xC3);
    // unaligned: the loop itself.
    let unaligned = code.len();
    code[jnz_disp_at] = (unaligned as isize - (jnz_disp_at as isize + 1)) as i8 as u8;
    code.extend_from_slice(&[0x0F, 0x01, 0xFC]);
    code.extend_from_slice(&[0x48, 0x83, 0xC0, 0x40]);
    code.extend_from_slice(&[cmp_rex, 0x39, cmp_modrm]);
    let back = unaligned as isize - (code.len() as isize + 2);
    code.extend_from_slice(&[0x72, back as i8 as u8]);
    code.push(0xC3);
    debug_assert!(code.len() <= ZERO_THUNK_SIZE);
    code
}

/// The zeroing loops in `code`, which starts at address `at`: each as its
/// offset, its length and its limit register.
fn find_zero_loops(code: &[u8], at: usize) -> Vec<(usize, usize, u8)> {
    let mut sites = Vec::new();
    let mut i = 0;
    while i + 12 <= code.len() {
        if code[i] == 0x0F && code[i + 1] == 0x01 && code[i + 2] == 0xFC {
            // `67 0F 01 FC` is `clzero` with a 32-bit address: not ours.
            if i > 0 && code[i - 1] == 0x67 {
                i += 3;
                continue;
            }
            let end = (i + WINDOW).min(code.len());
            let ip = (at + i) as u64;
            let decoded = classify(&code[i..end], ip);
            if let Some(Op::ZeroLoop { limit }) = decoded.op {
                let len = (decoded.next - ip) as usize;
                if limit != 0 && limit != 4 && limit < 16 && len >= 5 && i + len <= code.len() {
                    sites.push((i, len, limit as u8));
                    i += len;
                    continue;
                }
            }
        }
        i += 1;
    }
    sites
}

/// Rewrites each site of `code` (which starts at address `at`) into a `call`
/// to its limit register's thunk in the block at `thunks`, the rest of the
/// loop no-operations. How many were rewritten.
fn patch_zero_loop_sites(code: &mut [u8], at: usize, thunks: usize, sites: &[(usize, usize, u8)]) -> anyhow::Result<usize> {
    for &(offset, len, limit) in sites {
        let target = thunks + usize::from(limit) * ZERO_THUNK_SIZE;
        let rel = target as i64 - (at + offset + 5) as i64;
        let Ok(rel) = i32::try_from(rel) else {
            anyhow::bail!("clzero thunk out of rel32 reach");
        };
        code[offset] = 0xE8;
        code[offset + 1..offset + 5].copy_from_slice(&rel.to_le_bytes());
        fill_nops(&mut code[offset + 5..offset + len]);
    }
    Ok(sites.len())
}

/// Writes the thunks into `block` (one page, writable), then makes it
/// executable.
#[cfg(windows)]
fn emit_zero_thunks(block: *mut u8) -> anyhow::Result<usize> {
    // SAFETY: `block` is a page of ours, writable.
    unsafe { std::ptr::write_bytes(block, 0xCC, 4096) };
    for limit in 1..16u8 {
        if limit == 4 {
            continue;
        }
        let code = build_zero_loop_thunk(limit);
        // SAFETY: the thunk of register `limit` lies in the page: 15 x 128 bytes fit in 4096.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), block.add(usize::from(limit) * ZERO_THUNK_SIZE), code.len()) };
    }
    let mut old = 0;
    // SAFETY: the page is ours.
    if unsafe { VirtualProtect(block as _, 4096, PAGE_EXECUTE_READ, &mut old) } == 0 {
        anyhow::bail!("VirtualProtect(clzero thunks) failed: {}", std::io::Error::last_os_error());
    }
    // SAFETY: the page now holds code, flushed before its first call.
    unsafe { FlushInstructionCache(GetCurrentProcess(), block as _, 4096) };
    Ok(block as usize)
}

/// On a host without native `CLZERO` (and unless `LARP_CLZERO_PATCH=0`),
/// rewrites every `clzero` zeroing loop in the executable sections of the
/// image just mapped into a `call` to a native thunk, so that the loop no
/// longer raises an exception. Returns how many loops it rewrote; the old
/// way (the emulation above) stays for anything it did not rewrite and for
/// unaligned addresses.
///
/// # Safety
/// `base` is the mapped image described by `info`, and no title code is
/// running in it yet.
#[cfg(windows)]
pub(crate) unsafe fn patch_clzero_loops(base: usize, info: &larp_pe::ImageInfo) -> anyhow::Result<usize> {
    if host_has_clzero() {
        return Ok(0);
    }
    if !parse_patch_flag(std::env::var(PATCH_VAR).ok().as_deref()) {
        tracing::info!("clzero: loops not patched ({PATCH_VAR}=0); each is emulated by exception");
        return Ok(0);
    }
    let mut found: Vec<(usize, usize, Vec<(usize, usize, u8)>)> = Vec::new();
    for section in info.sections.iter().filter(|s| s.characteristics & SCN_MEM_EXECUTE != 0) {
        let start = base + section.rva as usize;
        let len = section.virtual_size as usize;
        if len < 12 {
            continue;
        }
        // SAFETY: the section of the image just mapped.
        let code = unsafe { std::slice::from_raw_parts(start as *const u8, len) };
        let sites = find_zero_loops(code, start);
        if !sites.is_empty() {
            found.push((start, len, sites));
        }
    }
    if found.is_empty() {
        tracing::info!("clzero: no zeroing loop in this image to patch");
        return Ok(0);
    }
    let block = crate::tls::near_block(base, info.size_of_image as usize, 4096)?;
    let thunks = emit_zero_thunks(block)?;
    let mut patched = 0;
    for (start, len, sites) in found {
        let mut old = 0;
        // SAFETY: the section of the image just mapped, made writable while it changes.
        if unsafe { VirtualProtect(start as _, len, PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
            anyhow::bail!("VirtualProtect(clzero code) failed: {}", std::io::Error::last_os_error());
        }
        // SAFETY: as above.
        let code = unsafe { std::slice::from_raw_parts_mut(start as *mut u8, len) };
        let done = patch_zero_loop_sites(code, start, thunks, &sites);
        // SAFETY: gives the section its protection back and flushes the code that changed.
        unsafe {
            VirtualProtect(start as _, len, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), start as _, len);
        }
        patched += done?;
    }
    tracing::info!(patched, "clzero: zeroing loops patched into native thunks (old way kept for unaligned addresses; {PATCH_VAR}=0 turns it off)");
    Ok(patched)
}

#[cfg(test)]
mod clzero_patch_tests {
    use super::*;

    /// The title's loop with its limit in register `limit` (1 to 15, not 4).
    fn loop_bytes(limit: u8) -> [u8; 12] {
        let rex = 0x48u8 | ((limit >> 3) << 2);
        let modrm = 0xC0u8 | ((limit & 7) << 3);
        [0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, rex, 0x39, modrm, 0x72, 0xF4]
    }

    #[test]
    fn the_flag_is_on_unless_turned_off() {
        assert!(parse_patch_flag(None));
        assert!(parse_patch_flag(Some("1")));
        assert!(parse_patch_flag(Some("")));
        assert!(!parse_patch_flag(Some("0")));
        assert!(!parse_patch_flag(Some(" off ")));
        assert!(!parse_patch_flag(Some("False")));
        assert!(!parse_patch_flag(Some("no")));
    }

    #[test]
    fn thunks_fit_and_contain_the_loop_for_every_limit_register() {
        for limit in (1..16u8).filter(|&l| l != 4) {
            let bytes = build_zero_loop_thunk(limit);
            assert!(bytes.len() <= ZERO_THUNK_SIZE);
            let at = bytes.windows(3).position(|w| w == [0x0F, 0x01, 0xFC]).expect("the cold loop");
            let d = classify(&bytes[at..], 0x1000 + at as u64);
            assert_eq!(d.op, Some(Op::ZeroLoop { limit: usize::from(limit) }));
            // The aligned part decodes cleanly, to the instruction that ends it.
            let mut dec = Decoder::with_ip(64, &bytes[..at], 0x1000, DecoderOptions::NONE);
            let mut last = Code::INVALID;
            while dec.can_decode() {
                let ins = dec.decode();
                assert_ne!(dec.last_error(), DecoderError::InvalidInstruction, "limit {limit}");
                last = ins.code();
            }
            assert_eq!(last, Code::Retnq);
        }
    }

    #[test]
    fn finding_and_patching_rewrites_the_loop_and_skips_the_32_bit_form() {
        let mut buf = vec![0x90u8; 80];
        buf[4] = 0x67;
        buf[5..17].copy_from_slice(&loop_bytes(2));
        buf[24..36].copy_from_slice(&loop_bytes(2));
        buf[40..52].copy_from_slice(&loop_bytes(12));
        // A clzero that is not followed by the loop is left alone.
        buf[60..63].copy_from_slice(&[0x0F, 0x01, 0xFC]);
        let at = 0x0000_7FF6_8000_0000usize;
        let thunks = 0x0000_7FF6_8010_0000usize;
        let sites = find_zero_loops(&buf, at);
        assert_eq!(sites, vec![(24, 12, 2), (40, 12, 12)]);
        assert_eq!(patch_zero_loop_sites(&mut buf, at, thunks, &sites).unwrap(), 2);
        assert_eq!(buf[24], 0xE8);
        let rel = (thunks + 2 * ZERO_THUNK_SIZE) as i64 - (at + 24 + 5) as i64;
        assert_eq!(&buf[25..29], &i32::try_from(rel).unwrap().to_le_bytes());
        assert_eq!(&buf[29..36], &[0x0F, 0x1F, 0x80, 0, 0, 0, 0]);
        assert_eq!(buf[40], 0xE8);
        assert_eq!(&buf[5..17], &loop_bytes(2), "the 32-bit form is untouched");
        assert_eq!(&buf[60..63], &[0x0F, 0x01, 0xFC]);
    }

    #[test]
    fn a_patch_out_of_reach_is_refused() {
        let mut buf = loop_bytes(2).to_vec();
        let at = 0x1000usize;
        let thunks = 0x0000_7FF6_8010_0000usize;
        assert!(patch_zero_loop_sites(&mut buf, at, thunks, &[(0, 12, 2)]).is_err());
    }

    /// Runs the thunk of register `limit` on a start and a limit, and the
    /// loop's own arithmetic on the same, and compares memory, RAX and the
    /// flags. On any x86-64 host.
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn the_native_thunk_does_what_the_loop_does() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, VirtualAlloc, VirtualFree};
        // SAFETY: a private allocation, freed below.
        let page = unsafe { VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as *mut u8;
        assert!(!page.is_null());
        let base = emit_zero_thunks(page).unwrap();
        #[repr(C, align(64))]
        struct Lines([u8; 64 * 8]);
        let mut buf = Lines([0xA5; 64 * 8]);
        let origin = buf.0.as_mut_ptr() as u64;
        // (start line, limit as an offset from the start of the buffer, in bytes): aligned starts only;
        // the limit may be anywhere, the loop zeroes lines while RAX < limit after the first.
        for (first, limit_at) in [(1u64, 6 * 64u64), (1, 6 * 64 + 17), (2, 2 * 64), (2, 64), (3, 4 * 64 - 1), (0, 7 * 64)] {
            buf.0.fill(0xA5);
            let start = origin + first * 64;
            let limit = origin + limit_at;
            let end_rax: u64;
            let flags: u64;
            // SAFETY: the thunk is in an executable page of ours and touches only RAX, the flags and the lines
            // between `start` and the line that holds `limit`, which lie in `buf`.
            unsafe {
                std::arch::asm!(
                    "call {thunk}",
                    "pushfq",
                    "pop {flags}",
                    thunk = in(reg) base + 2 * ZERO_THUNK_SIZE,
                    flags = out(reg) flags,
                    inout("rax") start => end_rax,
                    in("rdx") limit,
                    out("rcx") _,
                );
            }
            // The loop: zero a line, step, while below the limit.
            let mut expect = origin + first * 64;
            let mut zeroed = Vec::new();
            loop {
                zeroed.push(expect);
                expect += 64;
                if expect >= limit {
                    break;
                }
            }
            assert_eq!(end_rax, expect, "start {first} limit {limit_at}");
            // CF is set when RAX < limit; the loop leaves with it clear.
            assert_eq!(flags & u64::from(CF), 0, "start {first} limit {limit_at}");
            for line in 0..8u64 {
                let hit = zeroed.contains(&(origin + line * 64));
                let want = if hit { 0 } else { 0xA5 };
                assert!(buf.0[(line * 64) as usize..(line * 64 + 64) as usize].iter().all(|&b| b == want), "line {line}, start {first} limit {limit_at}");
            }
        }
        // SAFETY: frees the page allocated above.
        unsafe { VirtualFree(page as _, 0, MEM_RELEASE) };
    }

    /// An unaligned start runs the real `clzero` in the thunk, which the
    /// handler's emulation does (called here directly, on any host).
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn an_unaligned_start_falls_back_on_the_emulation() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, VirtualAlloc, VirtualFree};
        // SAFETY: a private allocation, freed below.
        let page = unsafe { VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as *mut u8;
        assert!(!page.is_null());
        let base = emit_zero_thunks(page).unwrap();
        #[repr(C, align(64))]
        struct Lines([u8; 64 * 6]);
        let mut buf = Lines([0x5A; 64 * 6]);
        for limit in [2u8, 9, 12, 15] {
            let thunk = base + usize::from(limit) * ZERO_THUNK_SIZE;
            // SAFETY: the thunk's bytes, which are mapped.
            let bytes = unsafe { std::slice::from_raw_parts(thunk as *const u8, ZERO_THUNK_SIZE) };
            let at = bytes.windows(3).position(|w| w == [0x0F, 0x01, 0xFC]).unwrap();
            buf.0.fill(0x5A);
            // SAFETY: a context of zeros is a valid value.
            let mut ctx: CONTEXT = unsafe { std::mem::zeroed() };
            ctx.Rip = (thunk + at) as u64;
            ctx.Rax = buf.0.as_mut_ptr() as u64 + 64 + 7;
            *gpr(&mut ctx, usize::from(limit)).unwrap() = buf.0.as_mut_ptr() as u64 + 64 * 3 + 7;
            // SAFETY: the context is ours; the thunk's bytes are mapped.
            assert_eq!(unsafe { emulate(&mut ctx) }, -1);
            assert_eq!(ctx.Rax, buf.0.as_mut_ptr() as u64 + 64 * 3 + 7);
            assert!(buf.0[..64].iter().all(|&b| b == 0x5A));
            // Lines 1 and 2: after the second RAX (199) is no longer below the limit (199).
            assert!(buf.0[64..64 * 3].iter().all(|&b| b == 0));
            assert!(buf.0[64 * 3..].iter().all(|&b| b == 0x5A));
        }
        // SAFETY: frees the page allocated above.
        unsafe { VirtualFree(page as _, 0, MEM_RELEASE) };
    }
}

#[cfg(test)]
mod region_tests {
    use super::*;

    #[test]
    fn the_variable_parses_to_the_default_when_unset_zero_or_invalid() {
        assert_eq!(REGION_USES, 65_536);
        assert_eq!(parse_region_uses(None), REGION_USES);
        assert_eq!(parse_region_uses(Some("0")), REGION_USES);
        assert_eq!(parse_region_uses(Some("")), REGION_USES);
        assert_eq!(parse_region_uses(Some("many")), REGION_USES);
        assert_eq!(parse_region_uses(Some("-5")), REGION_USES);
        assert_eq!(parse_region_uses(Some("99999999999")), REGION_USES);
        assert_eq!(parse_region_uses(Some(" 4096 ")), 4096);
        assert_eq!(parse_region_uses(Some("7")), 7);
    }

    #[test]
    fn a_remembered_region_expires_after_its_answers() {
        let mut regions = Regions::EMPTY;
        regions.remember(0x1000, 0x3000, 3);
        for _ in 0..3 {
            assert_eq!(regions.find(0x2000), Some(0x3000));
        }
        assert_eq!(regions.find(0x2000), None, "expired: Windows must be asked again");
        assert_eq!(regions.find(0x5000), None, "outside any region");
    }

    /// A region freed (and then given back read-only at the same place) is
    /// refused as soon as its allowance is spent: the memory is never written
    /// on the strength of an answer older than the allowance.
    #[cfg(windows)]
    #[test]
    fn a_region_freed_then_reused_is_refused_once_its_answers_run_out() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READONLY, PAGE_READWRITE, VirtualAlloc,
            VirtualFree,
        };
        let uses = REGION_USES_SET.load(Relaxed);
        // SAFETY: a private allocation of one page, freed below.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        assert!(!base.is_null());
        let at = base as u64 + 8;
        assert_eq!(writable_end(at), Some(base as u64 + 0x1000));
        // SAFETY: frees the page allocated above.
        assert_ne!(unsafe { VirtualFree(base, 0, MEM_RELEASE) }, 0);
        // The allowance is still being spent: the old answer holds, one less each time (the first
        // query gave `uses` of them).
        for _ in 0..uses {
            assert_eq!(writable_end(at), Some(base as u64 + 0x1000));
        }
        // Freed: nothing is mapped there any more.
        assert_eq!(writable_end(at), None);
        // The same address given back read-only is refused too.
        // SAFETY: asks for the freed address again; null if somebody took it meanwhile.
        let again = unsafe { VirtualAlloc(base, 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_READONLY) };
        if !again.is_null() {
            assert_eq!(writable_end(at), None);
            // SAFETY: frees the page allocated just above.
            unsafe { VirtualFree(again, 0, MEM_RELEASE) };
        }
    }
}
