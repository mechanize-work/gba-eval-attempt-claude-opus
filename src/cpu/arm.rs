use crate::bus::Bus;
use super::alu::{add_with_carry, set_nz, shift, sub_with_borrow};
use super::{cond_passed, Cpu, FLAG_C, FLAG_N, FLAG_T, FLAG_V, FLAG_Z, MODE_SVC};

pub fn execute(cpu: &mut Cpu, bus: &mut Bus, op: u32) -> u32 {
    let cond = (op >> 28) & 0xF;
    if !cond_passed(cond, cpu.cpsr) {
        return 1;
    }

    // Decode
    if (op & 0x0FFF_FFF0) == 0x012F_FF10 {
        // BX
        return op_bx(cpu, bus, op);
    }
    if (op & 0x0E00_0000) == 0x0A00_0000 {
        // B / BL
        return op_b(cpu, bus, op);
    }
    if (op & 0x0F00_0000) == 0x0F00_0000 {
        // SWI
        return op_swi(cpu, bus, op);
    }
    if (op & 0x0FB0_0FF0) == 0x0100_0090 {
        // SWP
        return op_swp(cpu, bus, op);
    }
    if (op & 0x0FC0_00F0) == 0x0000_0090 {
        // MUL/MLA
        return op_mul(cpu, op);
    }
    if (op & 0x0F80_00F0) == 0x0080_0090 {
        // UMULL/UMLAL/SMULL/SMLAL
        return op_mull(cpu, op);
    }
    if (op & 0x0E00_0090) == 0x0000_0090 {
        // Halfword/Signed transfer (with reg/imm offset)
        if (op & 0x60) != 0 {
            return op_halfword(cpu, bus, op);
        }
    }
    // PSR transfer (MRS/MSR) — must come before data processing
    if (op & 0x0FBF_0FFF) == 0x010F_0000 {
        return op_mrs(cpu, op);
    }
    if (op & 0x0DB0_F000) == 0x0120_F000 {
        return op_msr(cpu, op);
    }

    if (op & 0x0E00_0000) == 0x0800_0000 {
        // LDM/STM
        return op_ldm_stm(cpu, bus, op);
    }
    if (op & 0x0C00_0000) == 0x0400_0000 {
        // LDR/STR
        return op_ldr_str(cpu, bus, op);
    }
    if (op & 0x0C00_0000) == 0x0000_0000 {
        // Data processing
        return op_data_processing(cpu, bus, op);
    }
    1
}

fn op_b(cpu: &mut Cpu, bus: &mut Bus, op: u32) -> u32 {
    let link = op & 0x0100_0000 != 0;
    let imm24 = op & 0x00FF_FFFF;
    let offset = ((imm24 << 8) as i32) >> 6;
    let pc = cpu.r[15];
    if link {
        cpu.r[14] = pc.wrapping_sub(4);
    }
    cpu.r[15] = pc.wrapping_add(offset as u32);
    cpu.flush_pipeline(bus);
    3
}

fn op_bx(cpu: &mut Cpu, bus: &mut Bus, op: u32) -> u32 {
    let rm = (op & 0xF) as usize;
    let v = cpu.r[rm];
    cpu.set_flag(FLAG_T, v & 1 != 0);
    cpu.r[15] = v & !1;
    cpu.flush_pipeline(bus);
    3
}

fn op_swi(cpu: &mut Cpu, bus: &mut Bus, op: u32) -> u32 {
    // ARM SWI uses byte (op >> 16) & 0xFF as the call number on ARM7TDMI BIOS
    let swi_num = ((op >> 16) & 0xFF) as u8;
    if super::thumb::hle_swi(cpu, bus, swi_num) {
        return 3;
    }
    let return_pc = cpu.r[15].wrapping_sub(4);
    let cpsr = cpu.cpsr;
    cpu.switch_mode(MODE_SVC);
    cpu.spsr = cpsr;
    cpu.r[14] = return_pc;
    cpu.set_flag(FLAG_T, false);
    cpu.cpsr |= 0x80;
    cpu.r[15] = 0x08;
    cpu.flush_pipeline(bus);
    3
}

fn op_mrs(cpu: &mut Cpu, op: u32) -> u32 {
    let rd = ((op >> 12) & 0xF) as usize;
    if op & 0x0040_0000 != 0 {
        cpu.r[rd] = cpu.spsr;
    } else {
        cpu.r[rd] = cpu.cpsr;
    }
    1
}

fn op_msr(cpu: &mut Cpu, op: u32) -> u32 {
    let imm = op & 0x0200_0000 != 0;
    let dest_spsr = op & 0x0040_0000 != 0;
    let mask_field = (op >> 16) & 0xF;
    let mut mask = 0u32;
    if mask_field & 0x1 != 0 { mask |= 0x0000_00FF; }
    if mask_field & 0x2 != 0 { mask |= 0x0000_FF00; }
    if mask_field & 0x4 != 0 { mask |= 0x00FF_0000; }
    if mask_field & 0x8 != 0 { mask |= 0xFF00_0000; }
    let val = if imm {
        let imm8 = op & 0xFF;
        let rot = ((op >> 8) & 0xF) * 2;
        imm8.rotate_right(rot)
    } else {
        cpu.r[(op & 0xF) as usize]
    };
    if dest_spsr {
        cpu.spsr = (cpu.spsr & !mask) | (val & mask);
    } else {
        let in_user = cpu.mode() == super::MODE_USER;
        let mut effective_mask = mask;
        if in_user { effective_mask &= 0xFF00_0000; }
        let new_cpsr = (cpu.cpsr & !effective_mask) | (val & effective_mask);
        let old_t = cpu.cpsr & FLAG_T;
        if (mask & 0xFF) != 0 && !in_user {
            // Mode change
            let new_mode = new_cpsr & 0x1F;
            cpu.switch_mode(new_mode);
            cpu.cpsr = (new_cpsr & !0x1F) | (cpu.cpsr & 0x1F);
        } else {
            cpu.cpsr = new_cpsr;
        }
        // If T flag toggled, the prefetched pipeline is from the wrong mode.
        if (cpu.cpsr & FLAG_T) != old_t {
            cpu.pipeline_valid = false;
        }
    }
    1
}

fn op_data_processing(cpu: &mut Cpu, bus: &mut Bus, op: u32) -> u32 {
    let imm = op & 0x0200_0000 != 0;
    let opcode = (op >> 21) & 0xF;
    let s = op & 0x0010_0000 != 0;
    let rn = ((op >> 16) & 0xF) as usize;
    let rd = ((op >> 12) & 0xF) as usize;

    let mut cycles = 1;

    let c_in = cpu.flag(FLAG_C);
    let (operand2, shifter_c) = if imm {
        let imm8 = op & 0xFF;
        let rot = ((op >> 8) & 0xF) * 2;
        let v = imm8.rotate_right(rot);
        let c = if rot == 0 { c_in } else { v & 0x8000_0000 != 0 };
        (v, c)
    } else {
        let rm = (op & 0xF) as usize;
        let mut rm_val = cpu.r[rm];
        let by_reg = op & 0x10 != 0;
        let typ = (op >> 5) & 3;
        let amount;
        if by_reg {
            let rs = ((op >> 8) & 0xF) as usize;
            // In shift-by-register form, all R15 reads see PC+12 (the prefetch
            // step inserts an extra 4 ahead of the normal exec_pc+8).
            let mut rs_val = cpu.r[rs];
            if rs == 15 { rs_val = rs_val.wrapping_add(4); }
            amount = rs_val & 0xFF;
            if rm == 15 { rm_val = rm_val.wrapping_add(4); }
            cycles += 1;
        } else {
            amount = (op >> 7) & 0x1F;
        }
        let imm_form = !by_reg;
        shift(typ, rm_val, amount, c_in, imm_form)
    };

    let mut rn_val = cpu.r[rn];
    if !imm && (op & 0x10 != 0) && rn == 15 {
        rn_val = rn_val.wrapping_add(4);
    }

    let (result, write_result) = match opcode {
        0x0 => (rn_val & operand2, true),                                    // AND
        0x1 => (rn_val ^ operand2, true),                                    // EOR
        0x2 => {
            let (r, c, v) = sub_with_borrow(rn_val, operand2, 1);
            if s { cpu.set_flag(FLAG_C, c); cpu.set_flag(FLAG_V, v); }
            (r, true)
        } // SUB
        0x3 => {
            let (r, c, v) = sub_with_borrow(operand2, rn_val, 1);
            if s { cpu.set_flag(FLAG_C, c); cpu.set_flag(FLAG_V, v); }
            (r, true)
        } // RSB
        0x4 => {
            let (r, c, v) = add_with_carry(rn_val, operand2, 0);
            if s { cpu.set_flag(FLAG_C, c); cpu.set_flag(FLAG_V, v); }
            (r, true)
        } // ADD
        0x5 => {
            let (r, c, v) = add_with_carry(rn_val, operand2, c_in as u32);
            if s { cpu.set_flag(FLAG_C, c); cpu.set_flag(FLAG_V, v); }
            (r, true)
        } // ADC
        0x6 => {
            let (r, c, v) = sub_with_borrow(rn_val, operand2, c_in as u32);
            if s { cpu.set_flag(FLAG_C, c); cpu.set_flag(FLAG_V, v); }
            (r, true)
        } // SBC
        0x7 => {
            let (r, c, v) = sub_with_borrow(operand2, rn_val, c_in as u32);
            if s { cpu.set_flag(FLAG_C, c); cpu.set_flag(FLAG_V, v); }
            (r, true)
        } // RSC
        0x8 => (rn_val & operand2, false),                                   // TST
        0x9 => (rn_val ^ operand2, false),                                   // TEQ
        0xA => {
            let (r, c, v) = sub_with_borrow(rn_val, operand2, 1);
            cpu.set_flag(FLAG_C, c); cpu.set_flag(FLAG_V, v);
            (r, false)
        } // CMP
        0xB => {
            let (r, c, v) = add_with_carry(rn_val, operand2, 0);
            cpu.set_flag(FLAG_C, c); cpu.set_flag(FLAG_V, v);
            (r, false)
        } // CMN
        0xC => (rn_val | operand2, true),                                    // ORR
        0xD => (operand2, true),                                             // MOV
        0xE => (rn_val & !operand2, true),                                   // BIC
        0xF => (!operand2, true),                                            // MVN
        _ => unreachable!(),
    };

    if s {
        // For logic ops, shifter carry comes from barrel shifter
        match opcode {
            0x0 | 0x1 | 0x8 | 0x9 | 0xC | 0xD | 0xE | 0xF => {
                cpu.set_flag(FLAG_C, shifter_c);
            }
            _ => {}
        }
        set_nz(cpu, result);
    }

    if write_result {
        cpu.r[rd] = result;
        if rd == 15 {
            if s {
                let spsr = cpu.spsr;
                let new_mode = spsr & 0x1F;
                cpu.switch_mode(new_mode);
                cpu.cpsr = spsr;
            }
            cpu.flush_pipeline(bus);
            cycles += 2;
        }
    } else if rd == 15 && s {
        // TST/TEQ/CMP/CMN with rd=15 and S — used for some return-from-exception
        let spsr = cpu.spsr;
        let new_mode = spsr & 0x1F;
        let old_t = cpu.cpsr & FLAG_T;
        cpu.switch_mode(new_mode);
        cpu.cpsr = spsr;
        // If T flag toggled, the prefetched pipeline is now from the wrong mode.
        if (cpu.cpsr & FLAG_T) != old_t {
            cpu.flush_pipeline(bus);
        }
    }

    cycles
}

fn op_mul(cpu: &mut Cpu, op: u32) -> u32 {
    let acc = op & 0x0020_0000 != 0;
    let s = op & 0x0010_0000 != 0;
    let rd = ((op >> 16) & 0xF) as usize;
    let rn = ((op >> 12) & 0xF) as usize;
    let rs = ((op >> 8) & 0xF) as usize;
    let rm = (op & 0xF) as usize;
    // Sample rs BEFORE the writeback so the cycle count reflects the original
    // multiplier value (the writeback may have overwritten it if rs==rd).
    let m = cpu.r[rs];
    let mut result = cpu.r[rm].wrapping_mul(m);
    if acc {
        result = result.wrapping_add(cpu.r[rn]);
    }
    cpu.r[rd] = result;
    if s {
        set_nz(cpu, result);
    }
    let cycles = if (m & 0xFFFF_FF00) == 0 || (m & 0xFFFF_FF00) == 0xFFFF_FF00 { 1 }
        else if (m & 0xFFFF_0000) == 0 || (m & 0xFFFF_0000) == 0xFFFF_0000 { 2 }
        else if (m & 0xFF00_0000) == 0 || (m & 0xFF00_0000) == 0xFF00_0000 { 3 }
        else { 4 };
    1 + cycles + if acc { 1 } else { 0 }
}

fn op_mull(cpu: &mut Cpu, op: u32) -> u32 {
    let signed = op & 0x0040_0000 != 0;
    let acc = op & 0x0020_0000 != 0;
    let s = op & 0x0010_0000 != 0;
    let rdhi = ((op >> 16) & 0xF) as usize;
    let rdlo = ((op >> 12) & 0xF) as usize;
    let rs = ((op >> 8) & 0xF) as usize;
    let rm = (op & 0xF) as usize;
    // Sample rs/rm BEFORE the writeback (rs/rm may equal rdhi/rdlo).
    let m_rm = cpu.r[rm];
    let m = cpu.r[rs];
    let result: u64 = if signed {
        let a = m_rm as i32 as i64;
        let b = m as i32 as i64;
        (a as i64).wrapping_mul(b as i64) as u64
    } else {
        (m_rm as u64).wrapping_mul(m as u64)
    };
    let result = if acc {
        let cur = ((cpu.r[rdhi] as u64) << 32) | (cpu.r[rdlo] as u64);
        result.wrapping_add(cur)
    } else {
        result
    };
    cpu.r[rdhi] = (result >> 32) as u32;
    cpu.r[rdlo] = result as u32;
    if s {
        cpu.set_flag(FLAG_N, result & 0x8000_0000_0000_0000 != 0);
        cpu.set_flag(FLAG_Z, result == 0);
    }
    let mul_cycles = if signed {
        if (m & 0xFFFF_FF00) == 0 || (m & 0xFFFF_FF00) == 0xFFFF_FF00 { 1 }
        else if (m & 0xFFFF_0000) == 0 || (m & 0xFFFF_0000) == 0xFFFF_0000 { 2 }
        else if (m & 0xFF00_0000) == 0 || (m & 0xFF00_0000) == 0xFF00_0000 { 3 }
        else { 4 }
    } else {
        if (m & 0xFFFF_FF00) == 0 { 1 }
        else if (m & 0xFFFF_0000) == 0 { 2 }
        else if (m & 0xFF00_0000) == 0 { 3 }
        else { 4 }
    };
    2 + mul_cycles + if acc { 1 } else { 0 }
}

fn op_swp(cpu: &mut Cpu, bus: &mut Bus, op: u32) -> u32 {
    let byte = op & 0x0040_0000 != 0;
    let rn = ((op >> 16) & 0xF) as usize;
    let rd = ((op >> 12) & 0xF) as usize;
    let rm = (op & 0xF) as usize;
    let addr = cpu.r[rn];
    // STR R15 stores PC+12 on ARM7TDMI (4 ahead of normal exec_pc+8 PC).
    let mut rm_val = cpu.r[rm];
    if rm == 15 { rm_val = rm_val.wrapping_add(4); }
    if byte {
        let v = bus.read8(addr);
        bus.write8(addr, rm_val as u8);
        cpu.r[rd] = v as u32;
    } else {
        let v = read_rotated_word(bus, addr);
        bus.write32(addr, rm_val);
        cpu.r[rd] = v;
    }
    4
}

fn read_rotated_word(bus: &mut Bus, addr: u32) -> u32 {
    let v = bus.read32(addr & !3);
    let r = (addr & 3) * 8;
    v.rotate_right(r)
}

fn op_halfword(cpu: &mut Cpu, bus: &mut Bus, op: u32) -> u32 {
    let p = op & 0x0100_0000 != 0;
    let u = op & 0x0080_0000 != 0;
    let i_imm = op & 0x0040_0000 != 0;
    let w = op & 0x0020_0000 != 0;
    let l = op & 0x0010_0000 != 0;
    let rn = ((op >> 16) & 0xF) as usize;
    let rd = ((op >> 12) & 0xF) as usize;
    let sh = (op >> 5) & 3;
    let offset = if i_imm {
        ((op >> 4) & 0xF0) | (op & 0xF)
    } else {
        cpu.r[(op & 0xF) as usize]
    };
    let mut addr = cpu.r[rn];
    let post = !p;
    if p {
        addr = if u { addr.wrapping_add(offset) } else { addr.wrapping_sub(offset) };
    }
    let mut cycles = 3;
    if l {
        let v = match sh {
            1 => {
                let raw = bus.read16(addr & !1) as u32;
                if addr & 1 != 0 { raw.rotate_right(8) } else { raw }
            }
            2 => bus.read8(addr) as i8 as i32 as u32,
            3 => {
                if addr & 1 != 0 {
                    bus.read8(addr) as i8 as i32 as u32
                } else {
                    bus.read16(addr) as i16 as i32 as u32
                }
            }
            _ => 0,
        };
        cpu.r[rd] = v;
        if rd == 15 {
            cpu.flush_pipeline(bus);
            cycles += 2;
        }
        // Add region waitstates for halfword (only matters for slow regions)
        let region = (addr >> 24) & 0xF;
        cycles += match region {
            0x8..=0xD => 2,  // ROM halfword
            _ => 0,
        };
    } else {
        // STR R15 stores PC+12 on ARM7TDMI (4 ahead of normal exec_pc+8 PC).
        let mut v = cpu.r[rd] as u32;
        if rd == 15 { v = v.wrapping_add(4); }
        bus.write16(addr & !1, v as u16);
        cycles = 2;
        let region = (addr >> 24) & 0xF;
        cycles += match region {
            0x8..=0xD => 2,
            _ => 0,
        };
    }
    if post {
        let new = if u { addr.wrapping_add(offset) } else { addr.wrapping_sub(offset) };
        cpu.r[rn] = new;
    } else if w {
        cpu.r[rn] = addr;
    }
    cycles
}

fn op_ldr_str(cpu: &mut Cpu, bus: &mut Bus, op: u32) -> u32 {
    let i = op & 0x0200_0000 != 0;
    let p = op & 0x0100_0000 != 0;
    let u = op & 0x0080_0000 != 0;
    let b = op & 0x0040_0000 != 0;
    let w = op & 0x0020_0000 != 0;
    let l = op & 0x0010_0000 != 0;
    let rn = ((op >> 16) & 0xF) as usize;
    let rd = ((op >> 12) & 0xF) as usize;

    let offset = if !i {
        op & 0xFFF
    } else {
        let rm = (op & 0xF) as usize;
        let typ = (op >> 5) & 3;
        let amt = (op >> 7) & 0x1F;
        let (v, _) = shift(typ, cpu.r[rm], amt, cpu.flag(FLAG_C), true);
        v
    };

    let mut addr = cpu.r[rn];
    let post = !p;
    if p {
        addr = if u { addr.wrapping_add(offset) } else { addr.wrapping_sub(offset) };
    }
    let mut cycles = 3;

    if l {
        let v = if b {
            bus.read8(addr) as u32
        } else {
            read_rotated_word(bus, addr)
        };
        // Add waitstate for slow memory regions
        let region = (addr >> 24) & 0xF;
        cycles += match region {
            0x2 => if b { 0 } else { 3 },  // EWRAM: word read = 6 cycles total
            0x8..=0xD => if b { 0 } else { 5 }, // ROM: word read = 8 cycles total
            _ => 0,
        };
        if post {
            let new = if u { cpu.r[rn].wrapping_add(offset) } else { cpu.r[rn].wrapping_sub(offset) };
            cpu.r[rn] = new;
        } else if w {
            cpu.r[rn] = addr;
        }
        cpu.r[rd] = v;
        if rd == 15 {
            cpu.flush_pipeline(bus);
            cycles += 2;
        }
    } else {
        let mut v = cpu.r[rd];
        if rd == 15 {
            v = v.wrapping_add(4);
        }
        if b {
            bus.write8(addr, v as u8);
        } else {
            bus.write32(addr & !3, v);
        }
        if post {
            let new = if u { cpu.r[rn].wrapping_add(offset) } else { cpu.r[rn].wrapping_sub(offset) };
            cpu.r[rn] = new;
        } else if w {
            cpu.r[rn] = addr;
        }
        let region = (addr >> 24) & 0xF;
        let extra = match region {
            0x2 => if b { 0 } else { 3 },  // EWRAM word write
            0x8..=0xD => 1, // ROM (rare to write but adds wait)
            _ => 0,
        };
        return 2 + extra;
    }
    cycles
}

fn op_ldm_stm(cpu: &mut Cpu, bus: &mut Bus, op: u32) -> u32 {
    let p = op & 0x0100_0000 != 0;
    let u = op & 0x0080_0000 != 0;
    let s = op & 0x0040_0000 != 0;
    let w = op & 0x0020_0000 != 0;
    let l = op & 0x0010_0000 != 0;
    let rn = ((op >> 16) & 0xF) as usize;
    let list = (op & 0xFFFF) as u16;

    let mut count = list.count_ones() as u32;
    let empty = count == 0;
    if empty { count = 16; }

    let base = cpu.r[rn];
    let total_size = count * 4;
    let (start_addr, writeback_addr) = if u {
        (base, base.wrapping_add(total_size))
    } else {
        (base.wrapping_sub(total_size), base.wrapping_sub(total_size))
    };
    let mut addr = start_addr;
    if u && p { addr = addr.wrapping_add(4); } // pre-increment
    if !u && !p { addr = addr.wrapping_add(4); } // post-decrement

    // S=1 LDM with PC in the list (or empty list, which implicitly transfers
    // R15) is the LDM(3) "exception return" form — registers go to the
    // current mode's bank and SPSR is restored. Otherwise (S=1 STM, or S=1
    // LDM without PC) registers go to/from the USER bank (LDM/STM(2)).
    let pc_in_list = (list & 0x8000) != 0 || empty;
    let user_bank = s && (!l || !pc_in_list);
    let saved_mode = cpu.mode();
    if user_bank {
        cpu.switch_mode(super::MODE_USER);
    }

    let mut first = true;
    let mut cycles = 2;
    let region_wait = match (start_addr >> 24) & 0xF {
        0x2 => 2, // EWRAM word access wait
        0x8..=0xD => 1, // ROM
        _ => 0,
    };
    let mut pending_spsr_restore = false;
    if !empty {
        for i in 0..16 {
            if list & (1 << i) == 0 { continue; }
            if l {
                cpu.r[i] = bus.read32(addr & !3);
                if i == 15 {
                    cpu.flush_pipeline(bus);
                    cycles += 2;
                    if s {
                        // Defer the CPSR/mode restore until after writeback so
                        // the base-register update applies to the OLD mode's
                        // bank, not the restored one.
                        pending_spsr_restore = true;
                    }
                }
            } else {
                let mut v = cpu.r[i];
                if i == 15 { v = v.wrapping_add(4); }
                if i == rn as usize && w {
                    // STM with base in list + writeback: original base if base
                    // is the lowest register in the list, otherwise new base.
                    v = if first { base } else { writeback_addr };
                }
                bus.write32(addr & !3, v);
            }
            addr = addr.wrapping_add(4);
            cycles += 1 + region_wait;
            first = false;
        }
    } else {
        // Empty list: GBA quirk — transfer R15, advance Rn by 0x40.
        // Use `addr` (already adjusted for pre/post and direction) so IB/DB
        // pick the right slot rather than always start_addr.
        if l {
            cpu.r[15] = bus.read32(addr & !3);
            cpu.flush_pipeline(bus);
            // Empty-list LDM transfers PC, so an S=1 form should restore
            // SPSR (LDM(3) semantics) — defer until after writeback so the
            // base-register update applies to the OLD mode's bank.
            if s {
                pending_spsr_restore = true;
            }
        } else {
            bus.write32(addr & !3, cpu.r[15].wrapping_add(4));
        }
    }

    if user_bank {
        cpu.switch_mode(saved_mode);
    }

    if w {
        // Suppress writeback only when the loaded value actually went into
        // the CURRENT mode's Rn. For LDM(2) (user_bank=true), the load went
        // to USER's Rn — the current mode's Rn is untouched and writeback
        // must still apply.
        let loaded_into_current_rn = l && (list & (1 << rn) != 0) && !user_bank;
        if !loaded_into_current_rn {
            cpu.r[rn] = writeback_addr;
        }
    }

    if pending_spsr_restore {
        let spsr = cpu.spsr;
        let new_mode = spsr & 0x1F;
        cpu.switch_mode(new_mode);
        cpu.cpsr = spsr;
    }
    cycles
}
