# zmu-bugs-repro

Fourteen bugs in the Cortex-M core of [zmu](https://github.com/jjkt/zmu) (`zmu_cortex_m` at commit
`72feb753`). In each, the emulator does something the Armv7-M architecture does not.

```
cargo xtask repro
```

Each case is a few Thumb instructions run on a bare `Processor` through zmu's public API. The
run prints what the architecture requires and what zmu does, and exits with 1 when they differ.

## How they were found

An STM32F429 (Cortex-M4F) firmware image ran in zmu and on the hardware. The image runs 313
test effects and hashes the output of each. On the hardware every hash matches. In zmu the
image first panicked or stalled at its first interrupt, then 128 of the 313 hashes differed.

- 1 was traced from a differing hash. The image's flags were watched instruction by
  instruction until one changed at an instruction that must leave them alone.
- 2, 3, 4 and 5 were found by a differential test: 71 Thumb instruction forms, with random and
  boundary operands and flags, against a model written from the Arm pseudocode.
- 6 was found reading the bus code while checking 5: CCR has a read arm and no write arm.
- 7 was found reading the exclusive monitor: it reports every store exclusive as passing.
- 8 and 9 were found through the image's timer interrupt (TIM5, IRQ 50). Enabling it panicked
  the emulator (9). Its pending bit then reached the wrong interrupt (8).
- 10 was found with 8 and 9 corrected: IRQ 50 then ran IRQ 22's handler.

11 and 12 were found through the CMSIS-DSP examples that zmu's own integration tests build
(`tests/cmsis`, Arm GNU Toolchain 10.3-2021.10). Their results were compared with QEMU and with
the same code built for the host with strict IEEE arithmetic; instruction traces of zmu and
QEMU were then compared step by step to the first differing register.

- 11: `arm_max_f32` built for the Cortex-M4F keeps its running maximum with
  `it mi; vmovmi.f32`, so it returned the last element instead of the largest
  (`arm_fft_bin_example`, `arm_matrix_example`).
- 12: `arm_mat_inverse_f32` built with `-Ofast` for the Cortex-M0 writes the identity matrix's
  ones with `stmia r4!, {r7}`, r7 = 1.0f (`arm_matrix_example`).

13 was found through the first firmware image after a small code change: in zmu it stopped
printing partway through its run and never ended. Its timer interrupt (TIM5) had arrived right
after an `it ne` whose condition failed. The handler's first instruction,
`push {r4, r5, r6, r7, lr}`, did not execute, so its epilogue popped values it had never pushed
and returned to address 0, and the image's MemManage handler spun from then on. A trace of the
last 4,000 instructions before the fault showed the skipped push.

14 was found reading the executor while tracing 13: of the loads that can write the PC, LDR
(literal) is the only one that reports itself as an ordinary instruction, so the step that
follows adds the instruction's size to the address it loaded.

## The bugs

| # | bug | where | the case: Arm / zmu |
|---|---|---|---|
| 1 | MVN (immediate) encoding T1 updates N, Z and C when S is 0 | `decode_MVN_imm_t1` returns `setflags: SetFlags::True` | `cmp r0, #0; mvn r1, #1; it eq; moveq r2, #1`: r2 = 1 / r2 = 0 |
| 2 | SMULL multiplies its operands as unsigned | `exec_smull` widens them with `i64::from(u32)` | -2 x 3: ffffffff:fffffffa / 00000002:fffffffa |
| 3 | SBFX sign-extends from bit `lsb + width - 1` of the field already shifted down, not from its top bit | `exec_sbfx` | `sbfx r0, r1, #4, #8`, field 0xf8: fffffff8 / 000000f8 |
| 4 | SDIV of 0x80000000 by -1 panics the emulator | `exec_sdiv` uses `/` on `i32` | 0x80000000 / zmu panics (`attempt to divide with overflow`) |
| 5 | UDIV and SDIV by zero raise a UsageFault although CCR.DIV_0_TRP is clear | `integer_zero_divide_trapping_enabled` returns `true` | r0 = 0, next instruction / UsageFault |
| 6 | Writes to CCR are ignored | the bus has no write arm for 0xE000ED14 | write 0x10, read back: 0x10 / 0 |
| 7 | STREX succeeds with no LDREX before it | `exclusive_monitors_pass` returns `true` | r3 = 1, memory 7 / r3 = 0, memory 5 |
| 8 | NVIC registers past word 0 of each bank (ISER1 and up, and the same for ICER, ISPR, ICPR, IABR) alias word 0 or 1 | the bus indexes words by `(addr - base) >> 5`; words are 4 bytes apart | write ISER1 = 1: ISER0 = 0, ISER1 = 1 / both 1 |
| 9 | Interrupts 32 and up have no exception state, so any use of one panics | `make_default_exception_priorities` creates IRQs 0..32; the NVIC arrays hold 496 | pend IRQ 40: pending / zmu panics (`Option::unwrap()` on `None`) |
| 10 | The NVIC numbers the interrupts of word n from n x 4, not n x 32 | `nvic_set_pending_exceptions`, `nvic_clear_unpended_exceptions` | enable and pend IRQ 40: IRQ 40's handler / IRQ 8's handler (8 and 10 together; with 8 and 9 corrected, IRQ 12's) |
| 11 | VMOV executes inside an IT block whose condition fails | the six VMOV handlers in `fp_register_transfer.rs` never call `condition_passed()` | s0 = 1.0, Z set, `it mi; vmovmi.f32 s0, s1`: s0 = 3f800000 / 40000000 |
| 12 | A 16-bit STM never stores r7 | `decode_STM_t1` masks the register list with `0b111_1111` | `stmia r4!, {r7}` (0xc480), r7 = 7: r4 + 4, memory 7 / r4 unchanged, memory 0 |
| 13 | An interrupt taken inside an IT block runs the start of its handler under the block's condition, and after the return the rest of the block runs unconditionally | `exception_taken` leaves `itstate` as it is; `push_stack` and `pop_stack` neither save nor restore it | Z set, IRQ 1 taken between `ite ne` and `movne r1, #1`, handler `movs r5, #1; bx lr`: r5 = 1, r1 = 0, r2 = 1 / r5 = 0, r1 = 1, r2 = 1 |
| 14 | LDR (literal) to the PC lands 4 bytes past the address it loads | `exec_ldr_lit` writes the PC and returns `Taken`, so the step adds the instruction's size to it | `ldr.w pc, [pc, #4]` loading 0x10d, `movs r2, #1` at 0x10c: r2 = 1 / r2 = 0 (zmu lands on 0x110) |

References: the Armv7-M Architecture Reference Manual (ARM DDI 0403E.e), and for what the
architecture leaves to the implementation, the Cortex-M4 Devices Generic User Guide (ARM DUI
0553A):

| # | section |
|---|---|
| 1 | A7.7.85 MVN (immediate): `setflags = (S == '1')` |
| 2 | A7.7.149 SMULL: `SInt(R[n]) * SInt(R[m])` |
| 3 | A7.7.126 SBFX: `SignExtend(R[n]<msbit:lsbit>, 32)` |
| 4 | A7.7.127 SDIV: `R[d] = result<31:0>` |
| 5 | A7.7.127 SDIV, A7.7.195 UDIV: the trap only if `IntegerZeroDivideTrappingEnabled()`; B3.2.8 CCR.DIV_0_TRP; DUI 0553A 4.3.7: a Cortex-M4 resets CCR to 0x00000200, DIV_0_TRP clear |
| 6 | B3.2.8 CCR: NONBASETHRDENA, USERSETMPEND, UNALIGN_TRP, DIV_0_TRP and BFHFNMIGN are read/write; whether STKALIGN is RO or RW is IMPLEMENTATION DEFINED; DUI 0553A 4.3.7: on a Cortex-M4 it is RW |
| 7 | A3.4.1 the local exclusive monitor: a store exclusive passes only in the Exclusive Access state |
| 8, 10 | B3.4.4 to B3.4.8 NVIC_ISERn, NVIC_ICERn, NVIC_ISPRn, NVIC_ICPRn, NVIC_IABRn: word n covers interrupts 32n to 32n + 31 |
| 9 | B1.2 the NVIC supports up to 496 external interrupts; B3.2.24 ICTR: the absolute maximum is 496 |
| 11 | A7.7.239 VMOV (immediate), A7.7.240 VMOV (register), A7.7.243 and A7.7.245 VMOV (core and floating-point registers): each begins `if ConditionPassed() then` |
| 12 | A7.7.159 STM, encoding T1: `registers = '00000000':register_list`, bits 7:0 |
| 13 | B1.5.6 Exception entry behavior: `PushStack()` stores `XPSR<31:10>`, which holds the IT bits, and `ExceptionTaken()` sets `EPSR.IT<7:0> = Zeros(8)`; B1.5.8 Exception return behavior: `PopStack()` restores `EPSR<26:24,15:10>`; B1.4.2, Table B1-2: IT[1:0] in EPSR[26:25], IT[7:2] in EPSR[15:10]; A7.3.3 ITSTATE |
| 14 | A7.7.44 LDR (literal): `if t == 15 then if address<1:0> == '00' then LoadWritePC(data)`; A2.3.1 `LoadWritePC()` |

## Layout

| path | what |
|---|---|
| `xtask/src/cases.rs` | the cases and the harness: a 1 KiB flash with a vector table, the program at 0x100, an idle loop for every other vector, handlers for IRQ 1, IRQ 8 and IRQ 40 |
| `xtask/asm/*.s` | the programs' assembly, one file each |
| `xtask/src/programs.rs` | the programs, generated from `xtask/asm/*.s` |
| `xtask/src/assemble.rs` | the generator: `cargo xtask programs` assembles each file with `llvm-mc`, writes a `.word` line as its four bytes, and rewrites `programs.rs` |

## Requirements

Rust 1.85 or later (zmu is edition 2024); `llvm-mc` on `PATH` only to regenerate the programs
(`cargo xtask programs`). The cases build `zmu_cortex_m` with the `armv7em` and
`fpv4-sp-d16` features.
