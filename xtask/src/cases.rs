use std::{
    panic::{self, AssertUnwindSafe},
    process::ExitCode,
    sync::Mutex,
};

use zmu_cortex_m::{
    Processor,
    bus::Bus,
    core::{
        exception::{Exception, ExceptionHandling},
        register::{BaseReg, Reg},
        reset::Reset,
    },
    executor::Executor,
};

use crate::programs;

pub struct Program {
    pub code: &'static [u8],
    pub end: usize,
}

const FLASH_SIZE: usize = 0x400;
const CODE: u32 = 0x100;
const IDLE: u32 = 0x200;
const IRQ8: u32 = 0x210;
const IRQ40: u32 = 0x220;
const IRQ1: u32 = 0x230;
const VECTORS: usize = 16 + 48;
const ITE_IN_IRQ_IN_IT: u32 = 8;
const STEP_CAP: usize = 1000;

fn put_word(flash: &mut [u8], at: usize, word: u32) {
    flash[at..at + 4].copy_from_slice(&word.to_le_bytes());
}

fn put_code(flash: &mut [u8], at: u32, program: &Program) {
    let at = at as usize;
    flash[at..at + program.code.len()].copy_from_slice(program.code);
}

fn machine(program: &Program) -> Processor {
    let mut flash = vec![0u8; FLASH_SIZE];
    put_word(&mut flash, 0, 0x2000_1000);
    for vector in 1..VECTORS {
        put_word(&mut flash, vector * 4, IDLE | 1);
    }
    put_word(&mut flash, 4, CODE | 1);
    put_word(&mut flash, (16 + 8) * 4, IRQ8 | 1);
    put_word(&mut flash, (16 + 40) * 4, IRQ40 | 1);
    put_word(&mut flash, (16 + 1) * 4, IRQ1 | 1);
    put_code(&mut flash, CODE, program);
    put_code(&mut flash, IDLE, &programs::IDLE);
    put_code(&mut flash, IRQ8, &programs::HANDLER_IRQ8);
    put_code(&mut flash, IRQ40, &programs::HANDLER_IRQ40);
    put_code(&mut flash, IRQ1, &programs::HANDLER_IRQ1);

    let mut p = Processor::new();
    p.flash_memory(FLASH_SIZE, &flash);
    p.reset().expect("reset");
    p
}

fn run_to(p: &mut Processor, pc: u32) {
    for _ in 0..STEP_CAP {
        if p.get_pc() == pc {
            break;
        }
        p.step();
    }
}

fn run_to_end(program: &Program) -> Processor {
    let mut p = machine(program);
    run_to(&mut p, CODE + program.end as u32);
    p
}

fn run_steps(program: &Program, steps: usize) -> Processor {
    let mut p = machine(program);
    for _ in 0..steps {
        p.step();
    }
    p
}

fn where_stopped(p: &mut Processor, program: &Program) -> String {
    let pc = p.get_pc();
    if pc == CODE + program.end as u32 {
        "reached the end".to_owned()
    } else if pc == IDLE {
        "in the fault handler".to_owned()
    } else {
        format!("pc {pc:#x}")
    }
}

struct Case {
    bug: &'static str,
    what: &'static str,
    expected: &'static str,
    run: fn() -> String,
}

const CASES: &[Case] = &[
    Case {
        bug: "1. MVN (immediate) T1 updates the flags when S is 0",
        what: "cmp r0, #0; mvn r1, #1; it eq; moveq r2, #1 -- MVN (T1, S=0) must keep Z",
        expected: "r2 = 1",
        run: || format!("r2 = {}", run_to_end(&programs::MVN).get_r(Reg::R2)),
    },
    Case {
        bug: "2. SMULL multiplies its operands as unsigned",
        what: "smull r0, r1, r2, r3 with r2 = -2, r3 = 3",
        expected: "r1:r0 = ffffffff:fffffffa",
        run: || {
            let p = run_to_end(&programs::SMULL);
            format!("r1:r0 = {:08x}:{:08x}", p.get_r(Reg::R1), p.get_r(Reg::R0))
        },
    },
    Case {
        bug: "3. SBFX sign-extends from the wrong bit",
        what: "sbfx r0, r1, #4, #8 with r1 = 0x0f80 (field 0xf8)",
        expected: "r0 = fffffff8",
        run: || format!("r0 = {:08x}", run_to_end(&programs::SBFX).get_r(Reg::R0)),
    },
    Case {
        bug: "4. SDIV of 0x80000000 by -1 panics the emulator",
        what: "sdiv r0, r1, r2 with r1 = 0x80000000, r2 = -1",
        expected: "r0 = 80000000",
        run: || format!("r0 = {:08x}", run_to_end(&programs::SDIV).get_r(Reg::R0)),
    },
    Case {
        bug: "5. Division by zero faults although CCR.DIV_0_TRP is clear",
        what: "udiv r0, r1, r2 with r2 = 0 and CCR.DIV_0_TRP clear (its reset value)",
        expected: "r0 = 0, reached the end",
        run: || {
            let mut p = run_to_end(&programs::UDIV_BY_ZERO);
            format!(
                "r0 = {}, {}",
                p.get_r(Reg::R0),
                where_stopped(&mut p, &programs::UDIV_BY_ZERO)
            )
        },
    },
    Case {
        bug: "6. CCR ignores writes",
        what: "str 0x10 (DIV_0_TRP) to CCR at 0xe000ed14, then ldr it back",
        expected: "CCR = 00000010",
        run: || format!("CCR = {:08x}", run_to_end(&programs::CCR).get_r(Reg::R2)),
    },
    Case {
        bug: "7. STREX succeeds without a preceding LDREX",
        what: "str 7 to [r0], then strex r3, r2 (= 5), [r0] with no ldrex before it",
        expected: "r3 = 1, memory = 7",
        run: || {
            let mut p = run_to_end(&programs::STREX);
            format!(
                "r3 = {}, memory = {}",
                p.get_r(Reg::R3),
                p.read32(0x2000_0000).unwrap_or(u32::MAX)
            )
        },
    },
    Case {
        bug: "8. NVIC registers past word 0 alias word 0",
        what: "str 1 to NVIC_ISER1 (enable IRQ 32), then read NVIC_ISER0 and NVIC_ISER1",
        expected: "ISER0 = 00000000, ISER1 = 00000001",
        run: || {
            let p = run_to_end(&programs::NVIC_ISER1);
            format!(
                "ISER0 = {:08x}, ISER1 = {:08x}",
                p.get_r(Reg::R2),
                p.get_r(Reg::R3)
            )
        },
    },
    Case {
        bug: "9. Interrupts 32 and up have no exception state",
        what: "pend IRQ 40 through the core API (an F429 has 91 IRQs)",
        expected: "IRQ 40 pending",
        run: || {
            let mut p = machine(&programs::IDLE);
            p.set_exception_pending(Exception::Interrupt { n: 40 });
            if p.exception_pending(Exception::Interrupt { n: 40 }) {
                "IRQ 40 pending".to_owned()
            } else {
                "IRQ 40 not pending".to_owned()
            }
        },
    },
    Case {
        bug: "10. NVIC numbers the interrupts of word n from n * 4 (seen with 8 and 9)",
        what: "enable and pend IRQ 40 through NVIC_ISER1 and NVIC_ISPR1; whose handler runs",
        expected: "IRQ 40's handler ran",
        run: || match run_steps(&programs::NVIC_IRQ40, 200).get_r(Reg::R5) {
            0 => "no IRQ handler ran".to_owned(),
            n => format!("IRQ {n}'s handler ran"),
        },
    },
    Case {
        bug: "11. VMOV ignores the IT condition",
        what: "s0 = 1.0, s1 = 2.0, Z set; it mi; vmovmi.f32 s0, s1 -- MI fails, s0 must stay 1.0",
        expected: "s0 = 3f800000",
        run: || format!("s0 = {:08x}", run_to_end(&programs::VMOV_IT).get_r(Reg::R3)),
    },
    Case {
        bug: "12. A 16-bit STM never stores r7",
        what: "r7 = 7; stmia r4!, {r7} (0xc480) with r4 = 0x20000000",
        expected: "r4 = 20000004, memory = 7",
        run: || {
            let mut p = run_to_end(&programs::STM_R7);
            format!(
                "r4 = {:08x}, memory = {}",
                p.get_r(Reg::R4),
                p.read32(0x2000_0000).unwrap_or(u32::MAX)
            )
        },
    },
    Case {
        bug: "13. An interrupt inside an IT block runs its handler under the block's condition",
        what: "Z set; IRQ 1 pends as `ite ne` executes, so it is taken before `movne r1, #1`; \
               its handler is movs r5, #1; bx lr",
        expected: "r5 = 1, r1 = 0, r2 = 1",
        run: || {
            let program = &programs::IRQ_IN_IT;
            let mut p = machine(program);
            run_to(&mut p, CODE + ITE_IN_IRQ_IN_IT);
            p.set_exception_pending(Exception::Interrupt { n: 1 });
            run_to(&mut p, CODE + program.end as u32);
            format!(
                "r5 = {}, r1 = {}, r2 = {}",
                p.get_r(Reg::R5),
                p.get_r(Reg::R1),
                p.get_r(Reg::R2)
            )
        },
    },
    Case {
        bug: "14. LDR (literal) to the PC lands past the loaded address",
        what: "ldr.w pc, [pc, #4] loads 0x10d: `movs r2, #1` at 0x10c, then `nop`, then the end",
        expected: "r2 = 1",
        run: || {
            format!(
                "r2 = {}",
                run_to_end(&programs::LDR_LITERAL_PC).get_r(Reg::R2)
            )
        },
    },
];

static PANIC: Mutex<String> = Mutex::new(String::new());

pub fn run() -> ExitCode {
    panic::set_hook(Box::new(|info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let at = info
            .location()
            .map(|l| {
                format!(
                    " at {}:{}",
                    l.file()
                        .rsplit(['/', '\\'])
                        .take(3)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<Vec<_>>()
                        .join("/"),
                    l.line()
                )
            })
            .unwrap_or_default();
        *PANIC.lock().unwrap() = format!("{message}{at}");
    }));

    println!("zmu_cortex_m 72feb753, built for armv7em with fpv4-sp-d16\n");

    let mut failed = 0;
    for case in CASES {
        let got = match panic::catch_unwind(AssertUnwindSafe(case.run)) {
            Ok(got) => got,
            Err(_) => format!("panics: {}", PANIC.lock().unwrap()),
        };
        let ok = got == case.expected;
        failed += usize::from(!ok);
        println!("[{}] {}", if ok { "as Arm" } else { "BUG" }, case.bug);
        println!("       {}", case.what);
        println!("       Arm: {}", case.expected);
        println!("       zmu: {got}\n");
    }
    println!(
        "{} of {} cases differ from the Arm architecture",
        failed,
        CASES.len()
    );
    ExitCode::from(u8::from(failed != 0))
}
