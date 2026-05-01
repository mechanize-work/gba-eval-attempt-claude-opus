use crate::bus::Bus;

pub mod arm;
pub mod thumb;
mod alu;

// CPSR / mode bits
pub const MODE_USER: u32 = 0x10;
pub const MODE_FIQ: u32 = 0x11;
pub const MODE_IRQ: u32 = 0x12;
pub const MODE_SVC: u32 = 0x13;
pub const MODE_ABT: u32 = 0x17;
pub const MODE_UND: u32 = 0x1B;
pub const MODE_SYSTEM: u32 = 0x1F;

pub const FLAG_N: u32 = 1 << 31;
pub const FLAG_Z: u32 = 1 << 30;
pub const FLAG_C: u32 = 1 << 29;
pub const FLAG_V: u32 = 1 << 28;
pub const FLAG_T: u32 = 1 << 5;
pub const FLAG_F: u32 = 1 << 6;
pub const FLAG_I: u32 = 1 << 7;

pub struct Cpu {
    pub r: [u32; 16],
    pub cpsr: u32,
    pub spsr: u32, // current mode's SPSR

    // Banked registers
    pub r8_fiq: u32,
    pub r9_fiq: u32,
    pub r10_fiq: u32,
    pub r11_fiq: u32,
    pub r12_fiq: u32,
    pub r13_fiq: u32,
    pub r14_fiq: u32,
    pub spsr_fiq: u32,

    pub r8_usr: u32,
    pub r9_usr: u32,
    pub r10_usr: u32,
    pub r11_usr: u32,
    pub r12_usr: u32,
    pub r13_usr: u32,
    pub r14_usr: u32,

    pub r13_irq: u32,
    pub r14_irq: u32,
    pub spsr_irq: u32,

    pub r13_svc: u32,
    pub r14_svc: u32,
    pub spsr_svc: u32,

    pub r13_abt: u32,
    pub r14_abt: u32,
    pub spsr_abt: u32,

    pub r13_und: u32,
    pub r14_und: u32,
    pub spsr_und: u32,

    pub pipeline: [u32; 2],
    pub pipeline_valid: bool,
    pub irq_count: u64,
}

impl Cpu {
    pub fn new() -> Self {
        Cpu {
            r: [0; 16],
            cpsr: MODE_SVC | FLAG_I | FLAG_F,
            spsr: 0,
            r8_fiq: 0, r9_fiq: 0, r10_fiq: 0, r11_fiq: 0, r12_fiq: 0,
            r13_fiq: 0, r14_fiq: 0, spsr_fiq: 0,
            r8_usr: 0, r9_usr: 0, r10_usr: 0, r11_usr: 0, r12_usr: 0,
            r13_usr: 0, r14_usr: 0,
            r13_irq: 0, r14_irq: 0, spsr_irq: 0,
            r13_svc: 0, r14_svc: 0, spsr_svc: 0,
            r13_abt: 0, r14_abt: 0, spsr_abt: 0,
            r13_und: 0, r14_und: 0, spsr_und: 0,
            pipeline: [0; 2],
            pipeline_valid: false,
            irq_count: 0,
        }
    }

    pub fn reset(&mut self) {
        self.r = [0; 16];
        // Clear banked registers and SPSRs — real hardware reset leaves
        // them undefined, but zero is what Cpu::new uses, so we mirror
        // that here to keep cold-reset and post-execution reset consistent.
        self.r8_fiq = 0; self.r9_fiq = 0; self.r10_fiq = 0; self.r11_fiq = 0;
        self.r12_fiq = 0; self.r13_fiq = 0; self.r14_fiq = 0;
        self.r8_usr = 0; self.r9_usr = 0; self.r10_usr = 0; self.r11_usr = 0;
        self.r12_usr = 0; self.r14_usr = 0;
        self.r14_irq = 0;
        self.r14_svc = 0;
        self.r13_abt = 0; self.r14_abt = 0;
        self.r13_und = 0; self.r14_und = 0;
        self.spsr_fiq = 0; self.spsr_irq = 0; self.spsr_svc = 0;
        self.spsr_abt = 0; self.spsr_und = 0;
        self.cpsr = MODE_SVC | FLAG_I | FLAG_F;
        self.spsr = 0;
        self.r13_svc = 0x03007FE0;
        self.r13_irq = 0x03007FA0;
        self.r13_usr = 0x03007F00;
        self.r[13] = self.r13_svc;
        self.r[15] = 0x0000_0000;
        self.pipeline_valid = false;
    }

    pub fn mode(&self) -> u32 { self.cpsr & 0x1F }
    pub fn thumb_mode(&self) -> bool { self.cpsr & FLAG_T != 0 }

    pub fn set_flag(&mut self, flag: u32, on: bool) {
        if on { self.cpsr |= flag; } else { self.cpsr &= !flag; }
    }
    pub fn flag(&self, flag: u32) -> bool { self.cpsr & flag != 0 }

    /// Switch CPU mode: bank/unbank registers and SPSR.
    pub fn switch_mode(&mut self, new_mode: u32) {
        let old_mode = self.mode();
        if old_mode == new_mode { return; }
        // Save current banked regs to old mode's bank
        match old_mode {
            MODE_USER | MODE_SYSTEM => {
                self.r8_usr = self.r[8]; self.r9_usr = self.r[9];
                self.r10_usr = self.r[10]; self.r11_usr = self.r[11];
                self.r12_usr = self.r[12]; self.r13_usr = self.r[13];
                self.r14_usr = self.r[14];
            }
            MODE_FIQ => {
                self.r8_fiq = self.r[8]; self.r9_fiq = self.r[9];
                self.r10_fiq = self.r[10]; self.r11_fiq = self.r[11];
                self.r12_fiq = self.r[12]; self.r13_fiq = self.r[13];
                self.r14_fiq = self.r[14];
                self.spsr_fiq = self.spsr;
            }
            MODE_IRQ => {
                self.r8_usr = self.r[8]; self.r9_usr = self.r[9];
                self.r10_usr = self.r[10]; self.r11_usr = self.r[11];
                self.r12_usr = self.r[12];
                self.r13_irq = self.r[13]; self.r14_irq = self.r[14];
                self.spsr_irq = self.spsr;
            }
            MODE_SVC => {
                self.r8_usr = self.r[8]; self.r9_usr = self.r[9];
                self.r10_usr = self.r[10]; self.r11_usr = self.r[11];
                self.r12_usr = self.r[12];
                self.r13_svc = self.r[13]; self.r14_svc = self.r[14];
                self.spsr_svc = self.spsr;
            }
            MODE_ABT => {
                self.r8_usr = self.r[8]; self.r9_usr = self.r[9];
                self.r10_usr = self.r[10]; self.r11_usr = self.r[11];
                self.r12_usr = self.r[12];
                self.r13_abt = self.r[13]; self.r14_abt = self.r[14];
                self.spsr_abt = self.spsr;
            }
            MODE_UND => {
                self.r8_usr = self.r[8]; self.r9_usr = self.r[9];
                self.r10_usr = self.r[10]; self.r11_usr = self.r[11];
                self.r12_usr = self.r[12];
                self.r13_und = self.r[13]; self.r14_und = self.r[14];
                self.spsr_und = self.spsr;
            }
            _ => {}
        }
        // Restore from new mode's bank
        match new_mode {
            MODE_USER | MODE_SYSTEM => {
                self.r[8] = self.r8_usr; self.r[9] = self.r9_usr;
                self.r[10] = self.r10_usr; self.r[11] = self.r11_usr;
                self.r[12] = self.r12_usr; self.r[13] = self.r13_usr;
                self.r[14] = self.r14_usr;
            }
            MODE_FIQ => {
                self.r[8] = self.r8_fiq; self.r[9] = self.r9_fiq;
                self.r[10] = self.r10_fiq; self.r[11] = self.r11_fiq;
                self.r[12] = self.r12_fiq; self.r[13] = self.r13_fiq;
                self.r[14] = self.r14_fiq;
                self.spsr = self.spsr_fiq;
            }
            MODE_IRQ => {
                self.r[8] = self.r8_usr; self.r[9] = self.r9_usr;
                self.r[10] = self.r10_usr; self.r[11] = self.r11_usr;
                self.r[12] = self.r12_usr;
                self.r[13] = self.r13_irq; self.r[14] = self.r14_irq;
                self.spsr = self.spsr_irq;
            }
            MODE_SVC => {
                self.r[8] = self.r8_usr; self.r[9] = self.r9_usr;
                self.r[10] = self.r10_usr; self.r[11] = self.r11_usr;
                self.r[12] = self.r12_usr;
                self.r[13] = self.r13_svc; self.r[14] = self.r14_svc;
                self.spsr = self.spsr_svc;
            }
            MODE_ABT => {
                self.r[8] = self.r8_usr; self.r[9] = self.r9_usr;
                self.r[10] = self.r10_usr; self.r[11] = self.r11_usr;
                self.r[12] = self.r12_usr;
                self.r[13] = self.r13_abt; self.r[14] = self.r14_abt;
                self.spsr = self.spsr_abt;
            }
            MODE_UND => {
                self.r[8] = self.r8_usr; self.r[9] = self.r9_usr;
                self.r[10] = self.r10_usr; self.r[11] = self.r11_usr;
                self.r[12] = self.r12_usr;
                self.r[13] = self.r13_und; self.r[14] = self.r14_und;
                self.spsr = self.spsr_und;
            }
            _ => {}
        }
        self.cpsr = (self.cpsr & !0x1F) | (new_mode & 0x1F);
    }

    /// Mark pipeline invalid so it will be refilled before the next instruction.
    pub fn flush_pipeline(&mut self, _bus: &mut Bus) {
        self.pipeline_valid = false;
    }

    fn refill_pipeline(&mut self, bus: &mut Bus) {
        if self.thumb_mode() {
            self.r[15] &= !1;
            self.pipeline[0] = bus.read16(self.r[15]) as u32;
            self.pipeline[1] = bus.read16(self.r[15].wrapping_add(2)) as u32;
            self.r[15] = self.r[15].wrapping_add(4);
        } else {
            self.r[15] &= !3;
            self.pipeline[0] = bus.read32(self.r[15]);
            self.pipeline[1] = bus.read32(self.r[15].wrapping_add(4));
            self.r[15] = self.r[15].wrapping_add(8);
        }
        self.pipeline_valid = true;
    }

    pub fn check_interrupt(&mut self, bus: &mut Bus) {
        if (bus.if_ & bus.ie) == 0 || !bus.ime { return; }
        if self.flag(FLAG_I) { return; }
        self.irq_count += 1;
        let pc_offset = if self.thumb_mode() { 4 } else { 8 };
        // If pipeline is invalid (just had a branch), r[15] holds the branch
        // target unadjusted; otherwise it holds exec_pc + pc_offset.
        let exec_pc = if self.pipeline_valid {
            self.r[15].wrapping_sub(pc_offset)
        } else {
            self.r[15]
        };
        let return_pc = exec_pc.wrapping_add(4);
        let cpsr_save = self.cpsr;
        self.switch_mode(MODE_IRQ);
        self.spsr = cpsr_save;
        self.r[14] = return_pc;
        self.set_flag(FLAG_T, false);
        self.set_flag(FLAG_I, true);
        self.r[15] = 0x18;
        self.flush_pipeline(bus);
        // ARM7TDMI IRQ exception entry takes ~3 cycles internal + some prefetch
        // overhead at the new vector. Real hardware: 1S + 2N + pipeline refill.
        bus.tick(3);
    }

    /// Step one instruction. Returns approximate cycle count.
    pub fn step(&mut self, bus: &mut Bus) -> u32 {
        // Track whether the CPU is currently executing outside BIOS so the
        // bus can return open-bus for BIOS reads from non-BIOS code.
        let pc_offset = if self.thumb_mode() { 4 } else { 8 };
        let exec_pc = if self.pipeline_valid {
            self.r[15].wrapping_sub(pc_offset)
        } else {
            self.r[15]
        };
        bus.outside_bios = exec_pc >= 0x4000;

        if bus.halted {
            // Step in 4-cycle chunks so we wake within a few cycles of an IRQ
            // rather than waiting up to 32 cycles for the tick batch to end.
            // Limited to a 32-cycle ceiling so the outer step loop keeps moving.
            bus.run_dma();
            let mut total = 0u32;
            while total < 32 && bus.halted {
                bus.tick(4);
                total += 4;
                bus.run_dma();
                if (bus.ie & bus.if_) != 0 {
                    bus.halted = false;
                }
            }
            // If IRQ woke us, dispatch synchronously so the user IRQ handler
            // runs immediately rather than waiting for the next cpu.step's
            // check_interrupt — this matches real-hardware IRQ-from-halt timing.
            if !bus.halted && (bus.ie & bus.if_) != 0 && bus.ime && !self.flag(FLAG_I) {
                self.check_interrupt(bus);
            }
            return total.max(4);
        }

        // DMA preempts the CPU; if any channel is active, run it (it ticks
        // bus cycles internally) before checking IRQ for this step.
        bus.run_dma();

        self.check_interrupt(bus);

        if !self.pipeline_valid {
            self.refill_pipeline(bus);
        }

        let thumb = self.thumb_mode();
        let opcode = self.pipeline[0];
        let cycles = if thumb {
            thumb::execute(self, bus, opcode as u16)
        } else {
            arm::execute(self, bus, opcode)
        };

        if !self.pipeline_valid {
            // A branch occurred; pipeline will be refilled at start of next step.
        } else {
            self.pipeline[0] = self.pipeline[1];
            if thumb {
                self.pipeline[1] = bus.read16(self.r[15]) as u32;
                self.r[15] = self.r[15].wrapping_add(2);
            } else {
                self.pipeline[1] = bus.read32(self.r[15]);
                self.r[15] = self.r[15].wrapping_add(4);
            }
        }

        bus.tick(cycles);
        cycles
    }
}

pub fn cond_passed(cond: u32, cpsr: u32) -> bool {
    let n = cpsr & FLAG_N != 0;
    let z = cpsr & FLAG_Z != 0;
    let c = cpsr & FLAG_C != 0;
    let v = cpsr & FLAG_V != 0;
    match cond & 0xF {
        0x0 => z,
        0x1 => !z,
        0x2 => c,
        0x3 => !c,
        0x4 => n,
        0x5 => !n,
        0x6 => v,
        0x7 => !v,
        0x8 => c && !z,
        0x9 => !c || z,
        0xA => n == v,
        0xB => n != v,
        0xC => !z && (n == v),
        0xD => z || (n != v),
        0xE => true,
        _ => false,  // 0xF: undefined / never executed on ARMv4
    }
}
