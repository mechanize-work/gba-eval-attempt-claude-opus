use crate::bus::Bus;
use super::alu::{add_with_carry, set_nz, shift, sub_with_borrow};
use super::{cond_passed, Cpu, FLAG_C, FLAG_T, FLAG_V, MODE_SVC};

/// 256-entry sine table covering 0..2π, scaled by 0x4000 (14-bit fixed point).
/// Used by BgAffineSet/ObjAffineSet HLE.
static SIN_TABLE: [i16; 256] = [
    0, 402, 804, 1205, 1606, 2006, 2404, 2801,
    3196, 3590, 3981, 4370, 4756, 5139, 5520, 5897,
    6270, 6639, 7005, 7366, 7723, 8076, 8423, 8765,
    9102, 9434, 9760, 10080, 10394, 10702, 11003, 11297,
    11585, 11866, 12140, 12406, 12665, 12916, 13160, 13395,
    13623, 13842, 14053, 14256, 14449, 14635, 14811, 14978,
    15137, 15286, 15426, 15557, 15679, 15791, 15893, 15986,
    16069, 16143, 16207, 16261, 16305, 16340, 16364, 16379,
    16384, 16379, 16364, 16340, 16305, 16261, 16207, 16143,
    16069, 15986, 15893, 15791, 15679, 15557, 15426, 15286,
    15137, 14978, 14811, 14635, 14449, 14256, 14053, 13842,
    13623, 13395, 13160, 12916, 12665, 12406, 12140, 11866,
    11585, 11297, 11003, 10702, 10394, 10080, 9760, 9434,
    9102, 8765, 8423, 8076, 7723, 7366, 7005, 6639,
    6270, 5897, 5520, 5139, 4756, 4370, 3981, 3590,
    3196, 2801, 2404, 2006, 1606, 1205, 804, 402,
    0, -402, -804, -1205, -1606, -2006, -2404, -2801,
    -3196, -3590, -3981, -4370, -4756, -5139, -5520, -5897,
    -6270, -6639, -7005, -7366, -7723, -8076, -8423, -8765,
    -9102, -9434, -9760, -10080, -10394, -10702, -11003, -11297,
    -11585, -11866, -12140, -12406, -12665, -12916, -13160, -13395,
    -13623, -13842, -14053, -14256, -14449, -14635, -14811, -14978,
    -15137, -15286, -15426, -15557, -15679, -15791, -15893, -15986,
    -16069, -16143, -16207, -16261, -16305, -16340, -16364, -16379,
    -16384, -16379, -16364, -16340, -16305, -16261, -16207, -16143,
    -16069, -15986, -15893, -15791, -15679, -15557, -15426, -15286,
    -15137, -14978, -14811, -14635, -14449, -14256, -14053, -13842,
    -13623, -13395, -13160, -12916, -12665, -12406, -12140, -11866,
    -11585, -11297, -11003, -10702, -10394, -10080, -9760, -9434,
    -9102, -8765, -8423, -8076, -7723, -7366, -7005, -6639,
    -6270, -5897, -5520, -5139, -4756, -4370, -3981, -3590,
    -3196, -2801, -2404, -2006, -1606, -1205, -804, -402,
];

#[inline]
fn sin14(theta: u8) -> i32 {
    SIN_TABLE[theta as usize] as i32
}

#[inline]
fn cos14(theta: u8) -> i32 {
    SIN_TABLE[theta.wrapping_add(0x40) as usize] as i32
}

pub fn execute(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    match (op >> 13) & 0x7 {
        0b000 => fmt1_2(cpu, op),
        0b001 => fmt3(cpu, op),
        0b010 => {
            if op & 0x1000 == 0 {
                if op & 0x0800 == 0 {
                    if op & 0x0400 != 0 {
                        fmt5(cpu, bus, op)
                    } else {
                        fmt4(cpu, op)
                    }
                } else {
                    fmt6(cpu, bus, op)
                }
            } else {
                if op & 0x0200 != 0 {
                    fmt8(cpu, bus, op)
                } else {
                    fmt7(cpu, bus, op)
                }
            }
        }
        0b011 => fmt9(cpu, bus, op),
        0b100 => {
            if op & 0x1000 != 0 {
                fmt11(cpu, bus, op)
            } else {
                fmt10(cpu, bus, op)
            }
        }
        0b101 => {
            if op & 0x1000 != 0 {
                if op & 0x0400 != 0 {
                    fmt14(cpu, bus, op)
                } else {
                    fmt13(cpu, op)
                }
            } else {
                fmt12(cpu, op)
            }
        }
        0b110 => {
            if op & 0x1000 == 0 {
                fmt15(cpu, bus, op)
            } else if (op >> 8) & 0xF == 0xF {
                fmt17(cpu, bus, op)
            } else {
                fmt16(cpu, bus, op)
            }
        }
        0b111 => {
            if op & 0x1000 == 0 {
                fmt18(cpu, bus, op)
            } else {
                fmt19(cpu, bus, op)
            }
        }
        _ => 1,
    }
}

// Format 1: LSL/LSR/ASR Rd, Rs, #Imm5
// Format 2: ADD/SUB Rd, Rs, Rn / #Imm3
fn fmt1_2(cpu: &mut Cpu, op: u16) -> u32 {
    let opc = (op >> 11) & 3;
    let rd = (op & 7) as usize;
    let rs = ((op >> 3) & 7) as usize;
    if opc == 3 {
        // ADD/SUB
        let i = op & 0x0400 != 0;
        let sub = op & 0x0200 != 0;
        let rn_or_imm = ((op >> 6) & 7) as u32;
        let v = if i { rn_or_imm } else { cpu.r[rn_or_imm as usize] };
        let (r, c, vf) = if sub { sub_with_borrow(cpu.r[rs], v, 1) }
                        else { add_with_carry(cpu.r[rs], v, 0) };
        cpu.r[rd] = r;
        cpu.set_flag(FLAG_C, c);
        cpu.set_flag(FLAG_V, vf);
        set_nz(cpu, r);
    } else {
        let amt = ((op >> 6) & 0x1F) as u32;
        let (r, c) = shift(opc as u32, cpu.r[rs], amt, cpu.flag(FLAG_C), true);
        cpu.r[rd] = r;
        cpu.set_flag(FLAG_C, c);
        set_nz(cpu, r);
    }
    1
}

// Format 3: MOV/CMP/ADD/SUB Rd, #Imm8
fn fmt3(cpu: &mut Cpu, op: u16) -> u32 {
    let opc = (op >> 11) & 3;
    let rd = ((op >> 8) & 7) as usize;
    let imm = (op & 0xFF) as u32;
    let rd_val = cpu.r[rd];
    match opc {
        0 => {
            cpu.r[rd] = imm;
            set_nz(cpu, imm);
        }
        1 => {
            let (r, c, v) = sub_with_borrow(rd_val, imm, 1);
            cpu.set_flag(FLAG_C, c);
            cpu.set_flag(FLAG_V, v);
            set_nz(cpu, r);
        }
        2 => {
            let (r, c, v) = add_with_carry(rd_val, imm, 0);
            cpu.r[rd] = r;
            cpu.set_flag(FLAG_C, c);
            cpu.set_flag(FLAG_V, v);
            set_nz(cpu, r);
        }
        3 => {
            let (r, c, v) = sub_with_borrow(rd_val, imm, 1);
            cpu.r[rd] = r;
            cpu.set_flag(FLAG_C, c);
            cpu.set_flag(FLAG_V, v);
            set_nz(cpu, r);
        }
        _ => unreachable!(),
    }
    1
}

// Format 4: ALU operations
fn fmt4(cpu: &mut Cpu, op: u16) -> u32 {
    let opc = (op >> 6) & 0xF;
    let rs = ((op >> 3) & 7) as usize;
    let rd = (op & 7) as usize;
    let a = cpu.r[rd];
    let b = cpu.r[rs];
    let c_in = cpu.flag(FLAG_C);
    let mut cycles = 1;
    match opc {
        0x0 => { let r = a & b; cpu.r[rd] = r; set_nz(cpu, r); }
        0x1 => { let r = a ^ b; cpu.r[rd] = r; set_nz(cpu, r); }
        0x2 => {
            let amt = b & 0xFF;
            let (r, c) = shift(0, a, amt, c_in, false);
            cpu.r[rd] = r;
            cpu.set_flag(FLAG_C, c);
            set_nz(cpu, r);
            cycles += 1;
        }
        0x3 => {
            let amt = b & 0xFF;
            let (r, c) = shift(1, a, amt, c_in, false);
            cpu.r[rd] = r;
            cpu.set_flag(FLAG_C, c);
            set_nz(cpu, r);
            cycles += 1;
        }
        0x4 => {
            let amt = b & 0xFF;
            let (r, c) = shift(2, a, amt, c_in, false);
            cpu.r[rd] = r;
            cpu.set_flag(FLAG_C, c);
            set_nz(cpu, r);
            cycles += 1;
        }
        0x5 => {
            let (r, c, v) = add_with_carry(a, b, c_in as u32);
            cpu.r[rd] = r;
            cpu.set_flag(FLAG_C, c);
            cpu.set_flag(FLAG_V, v);
            set_nz(cpu, r);
        }
        0x6 => {
            let (r, c, v) = sub_with_borrow(a, b, c_in as u32);
            cpu.r[rd] = r;
            cpu.set_flag(FLAG_C, c);
            cpu.set_flag(FLAG_V, v);
            set_nz(cpu, r);
        }
        0x7 => {
            let amt = b & 0xFF;
            let (r, c) = shift(3, a, amt, c_in, false);
            cpu.r[rd] = r;
            cpu.set_flag(FLAG_C, c);
            set_nz(cpu, r);
            cycles += 1;
        }
        0x8 => {
            let r = a & b;
            set_nz(cpu, r);
        }
        0x9 => {
            let (r, c, v) = sub_with_borrow(0, b, 1);
            cpu.r[rd] = r;
            cpu.set_flag(FLAG_C, c);
            cpu.set_flag(FLAG_V, v);
            set_nz(cpu, r);
        }
        0xA => {
            let (r, c, v) = sub_with_borrow(a, b, 1);
            cpu.set_flag(FLAG_C, c);
            cpu.set_flag(FLAG_V, v);
            set_nz(cpu, r);
        }
        0xB => {
            let (r, c, v) = add_with_carry(a, b, 0);
            cpu.set_flag(FLAG_C, c);
            cpu.set_flag(FLAG_V, v);
            set_nz(cpu, r);
        }
        0xC => { let r = a | b; cpu.r[rd] = r; set_nz(cpu, r); }
        0xD => {
            let r = a.wrapping_mul(b);
            cpu.r[rd] = r;
            set_nz(cpu, r);
            // ARM7TDMI MUL: 1 + m cycles, where m = 1..4 depending on multiplier (Rs).
            let m = b;
            let mc = if (m & 0xFFFF_FF00) == 0 || (m & 0xFFFF_FF00) == 0xFFFF_FF00 { 1 }
                else if (m & 0xFFFF_0000) == 0 || (m & 0xFFFF_0000) == 0xFFFF_0000 { 2 }
                else if (m & 0xFF00_0000) == 0 || (m & 0xFF00_0000) == 0xFF00_0000 { 3 }
                else { 4 };
            cycles += mc;
        }
        0xE => { let r = a & !b; cpu.r[rd] = r; set_nz(cpu, r); }
        0xF => { let r = !b; cpu.r[rd] = r; set_nz(cpu, r); }
        _ => unreachable!(),
    }
    cycles
}

// Format 5: Hi register / branch exchange
fn fmt5(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let opc = (op >> 8) & 3;
    let h1 = op & 0x80 != 0;
    let h2 = op & 0x40 != 0;
    let rs = ((op >> 3) & 7) as usize | if h2 { 8 } else { 0 };
    let rd = (op & 7) as usize | if h1 { 8 } else { 0 };
    let a = cpu.r[rd];
    let b = cpu.r[rs];
    match opc {
        0 => {
            let r = a.wrapping_add(b);
            cpu.r[rd] = r;
            if rd == 15 {
                cpu.r[15] &= !1;
                cpu.flush_pipeline(bus);
                return 3;
            }
        }
        1 => {
            let (r, c, v) = sub_with_borrow(a, b, 1);
            cpu.set_flag(FLAG_C, c);
            cpu.set_flag(FLAG_V, v);
            set_nz(cpu, r);
        }
        2 => {
            // MOV
            cpu.r[rd] = b;
            if rd == 15 {
                cpu.r[15] &= !1;
                cpu.flush_pipeline(bus);
                return 3;
            }
        }
        3 => {
            // BX
            cpu.set_flag(FLAG_T, b & 1 != 0);
            cpu.r[15] = b & !1;
            cpu.flush_pipeline(bus);
            return 3;
        }
        _ => unreachable!(),
    }
    1
}

// Format 6: PC-relative load
fn fmt6(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let rd = ((op >> 8) & 7) as usize;
    let imm = (op & 0xFF) as u32 * 4;
    let pc = cpu.r[15] & !2;
    let addr = pc.wrapping_add(imm);
    cpu.r[rd] = bus.read32(addr & !3);
    3
}

// Format 7: Load/store with register offset
fn fmt7(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let l = op & 0x0800 != 0;
    let b = op & 0x0400 != 0;
    let ro = ((op >> 6) & 7) as usize;
    let rb = ((op >> 3) & 7) as usize;
    let rd = (op & 7) as usize;
    let addr = cpu.r[rb].wrapping_add(cpu.r[ro]);
    if l {
        if b { cpu.r[rd] = bus.read8(addr) as u32; }
        else {
            let v = bus.read32(addr & !3);
            let r = (addr & 3) * 8;
            cpu.r[rd] = v.rotate_right(r);
        }
        3
    } else {
        if b { bus.write8(addr, cpu.r[rd] as u8); }
        else { bus.write32(addr & !3, cpu.r[rd]); }
        2
    }
}

// Format 8: Load/store sign-extended byte/halfword
fn fmt8(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let h = op & 0x0800 != 0;
    let s = op & 0x0400 != 0;
    let ro = ((op >> 6) & 7) as usize;
    let rb = ((op >> 3) & 7) as usize;
    let rd = (op & 7) as usize;
    let addr = cpu.r[rb].wrapping_add(cpu.r[ro]);
    match (s, h) {
        (false, false) => {
            // STRH
            bus.write16(addr & !1, cpu.r[rd] as u16);
            2
        }
        (false, true) => {
            // LDRH
            let v = bus.read16(addr & !1) as u32;
            cpu.r[rd] = if addr & 1 != 0 { v.rotate_right(8) } else { v };
            3
        }
        (true, false) => {
            // LDRSB
            cpu.r[rd] = bus.read8(addr) as i8 as i32 as u32;
            3
        }
        (true, true) => {
            // LDRSH
            cpu.r[rd] = if addr & 1 != 0 {
                bus.read8(addr) as i8 as i32 as u32
            } else {
                bus.read16(addr) as i16 as i32 as u32
            };
            3
        }
    }
}

// Format 9: Load/store with immediate offset
fn fmt9(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let b = op & 0x1000 != 0;
    let l = op & 0x0800 != 0;
    let imm = ((op >> 6) & 0x1F) as u32;
    let rb = ((op >> 3) & 7) as usize;
    let rd = (op & 7) as usize;
    let off = if b { imm } else { imm * 4 };
    let addr = cpu.r[rb].wrapping_add(off);
    if l {
        if b { cpu.r[rd] = bus.read8(addr) as u32; }
        else {
            let v = bus.read32(addr & !3);
            let r = (addr & 3) * 8;
            cpu.r[rd] = v.rotate_right(r);
        }
        3
    } else {
        if b { bus.write8(addr, cpu.r[rd] as u8); }
        else { bus.write32(addr & !3, cpu.r[rd]); }
        2
    }
}

// Format 10: Load/store halfword
fn fmt10(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let l = op & 0x0800 != 0;
    let imm = ((op >> 6) & 0x1F) as u32 * 2;
    let rb = ((op >> 3) & 7) as usize;
    let rd = (op & 7) as usize;
    let addr = cpu.r[rb].wrapping_add(imm);
    if l {
        let v = bus.read16(addr & !1) as u32;
        cpu.r[rd] = if addr & 1 != 0 { v.rotate_right(8) } else { v };
        3
    } else {
        bus.write16(addr & !1, cpu.r[rd] as u16);
        2
    }
}

// Format 11: SP-relative load/store
fn fmt11(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let l = op & 0x0800 != 0;
    let rd = ((op >> 8) & 7) as usize;
    let imm = (op & 0xFF) as u32 * 4;
    let addr = cpu.r[13].wrapping_add(imm);
    if l {
        let v = bus.read32(addr & !3);
        let r = (addr & 3) * 8;
        cpu.r[rd] = v.rotate_right(r);
        3
    } else {
        bus.write32(addr & !3, cpu.r[rd]);
        2
    }
}

// Format 12: Load address
fn fmt12(cpu: &mut Cpu, op: u16) -> u32 {
    let sp = op & 0x0800 != 0;
    let rd = ((op >> 8) & 7) as usize;
    let imm = (op & 0xFF) as u32 * 4;
    if sp {
        cpu.r[rd] = cpu.r[13].wrapping_add(imm);
    } else {
        cpu.r[rd] = (cpu.r[15] & !2).wrapping_add(imm);
    }
    1
}

// Format 13: Add offset to SP
fn fmt13(cpu: &mut Cpu, op: u16) -> u32 {
    let s = op & 0x80 != 0;
    let imm = (op & 0x7F) as u32 * 4;
    cpu.r[13] = if s { cpu.r[13].wrapping_sub(imm) } else { cpu.r[13].wrapping_add(imm) };
    1
}

// Format 14: Push/pop
fn fmt14(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let l = op & 0x0800 != 0;
    let r = op & 0x0100 != 0;
    let list = (op & 0xFF) as u16;
    let mut count = list.count_ones();
    if r { count += 1; }
    let mut cycles = 2;
    if l {
        // POP
        let mut sp = cpu.r[13];
        for i in 0..8 {
            if list & (1 << i) != 0 {
                cpu.r[i] = bus.read32(sp & !3);
                sp = sp.wrapping_add(4);
                cycles += 1;
            }
        }
        if r {
            cpu.r[15] = bus.read32(sp & !3) & !1;
            sp = sp.wrapping_add(4);
            cpu.flush_pipeline(bus);
            cycles += 3;
        }
        cpu.r[13] = sp;
    } else {
        // PUSH
        let mut sp = cpu.r[13].wrapping_sub(count * 4);
        cpu.r[13] = sp;
        for i in 0..8 {
            if list & (1 << i) != 0 {
                bus.write32(sp & !3, cpu.r[i]);
                sp = sp.wrapping_add(4);
                cycles += 1;
            }
        }
        if r {
            bus.write32(sp & !3, cpu.r[14]);
            cycles += 1;
        }
    }
    cycles
}

// Format 15: Multiple load/store
fn fmt15(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let l = op & 0x0800 != 0;
    let rb = ((op >> 8) & 7) as usize;
    let list = (op & 0xFF) as u16;
    let mut addr = cpu.r[rb];
    let base = addr;
    let mut cycles = 2;
    let empty = list == 0;
    if empty {
        if l {
            cpu.r[15] = bus.read32(addr & !3);
            cpu.flush_pipeline(bus);
        } else {
            bus.write32(addr & !3, cpu.r[15].wrapping_add(2));
        }
        cpu.r[rb] = base.wrapping_add(0x40);
        return cycles;
    }
    let count = list.count_ones();
    let writeback_addr = base.wrapping_add(count * 4);
    let mut first = true;
    for i in 0..8 {
        if list & (1 << i) != 0 {
            if l {
                cpu.r[i] = bus.read32(addr & !3);
            } else {
                let mut v = cpu.r[i];
                if i == rb {
                    // STMIA with base in list: original base if first, else writeback.
                    v = if first { base } else { writeback_addr };
                }
                bus.write32(addr & !3, v);
            }
            addr = addr.wrapping_add(4);
            cycles += 1;
            first = false;
        }
    }
    let loaded_rb = l && (list & (1 << rb) != 0);
    if !loaded_rb {
        cpu.r[rb] = addr;
    }
    cycles
}

// Format 16: Conditional branch
fn fmt16(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let cond = (op >> 8) & 0xF;
    let off = (op & 0xFF) as i8 as i32 * 2;
    if !cond_passed(cond as u32, cpu.cpsr) { return 1; }
    cpu.r[15] = cpu.r[15].wrapping_add(off as u32);
    cpu.flush_pipeline(bus);
    3
}

// Format 17: SWI
fn fmt17(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let swi_num = (op & 0xFF) as u8;
    if hle_swi(cpu, bus, swi_num) {
        return 3;
    }
    let return_pc = cpu.r[15].wrapping_sub(2);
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

/// High-level emulation of selected BIOS SWI calls. Returns true if handled
/// (and the SWI should not be dispatched to BIOS).
/// Wait for an IRQ matching `mask` to fire, then dispatch it synchronously so
/// the user IRQ handler runs DURING the halt (matching real BIOS). Used by
/// Halt/Stop/CustomHalt/IntrWait HLEs. r[15] is advanced past the SWI before
/// `check_interrupt` so the IRQ's return_pc points to the instruction after
/// the SWI rather than the SWI itself.
fn halt_spin_and_dispatch(cpu: &mut Cpu, bus: &mut Bus, mask: u16) {
    // Re-set halted=true each iteration so non-matching IRQs (e.g., timer
    // during a VBlankIntrWait) don't prematurely break the wait.
    for _ in 0..3_200_000u32 {
        bus.halted = true;
        bus.run_dma();
        bus.tick(4);
        if (bus.ie & bus.if_ & mask) != 0 {
            break;
        }
    }
    bus.halted = false;
    if (bus.ie & bus.if_) != 0 && bus.ime && !cpu.flag(super::FLAG_I) {
        let pc_advance = if cpu.thumb_mode() { 2 } else { 4 };
        cpu.r[15] = cpu.r[15].wrapping_add(pc_advance);
        cpu.check_interrupt(bus);
    }
}

pub fn hle_swi(cpu: &mut Cpu, bus: &mut Bus, num: u8) -> bool {
    match num {
        0x00 => {
            // SoftReset: clear last 0x200 bytes of IWRAM, restore state, jump.
            let mode = bus.iwram[0x7FFA];
            for b in bus.iwram[0x7E00..0x8000].iter_mut() { *b = 0; }
            cpu.r = [0; 16];
            // Clear ALL banked registers (R8-R14 in each non-current mode +
            // SPSRs); real BIOS SoftReset zeros these, not just the live regs.
            cpu.r8_fiq = 0; cpu.r9_fiq = 0; cpu.r10_fiq = 0; cpu.r11_fiq = 0;
            cpu.r12_fiq = 0; cpu.r13_fiq = 0; cpu.r14_fiq = 0;
            cpu.r8_usr = 0; cpu.r9_usr = 0; cpu.r10_usr = 0; cpu.r11_usr = 0;
            cpu.r12_usr = 0; cpu.r14_usr = 0;
            cpu.r14_irq = 0;
            cpu.r14_svc = 0;
            cpu.r13_abt = 0; cpu.r14_abt = 0;
            cpu.r13_und = 0; cpu.r14_und = 0;
            cpu.spsr_fiq = 0; cpu.spsr_irq = 0; cpu.spsr_svc = 0;
            cpu.spsr_abt = 0; cpu.spsr_und = 0;
            cpu.spsr = 0;
            // Per BIOS spec: SYSTEM mode, IRQs/FIQs masked at CPSR level.
            cpu.cpsr = super::MODE_SYSTEM | super::FLAG_I | super::FLAG_F;
            cpu.r13_svc = 0x03007FE0;
            cpu.r13_irq = 0x03007FA0;
            cpu.r13_usr = 0x03007F00;
            cpu.r[13] = cpu.r13_usr;
            cpu.r[15] = if mode == 0 { 0x08000000 } else { 0x02000000 };
            // Disable interrupts at boot; ensure halt/stop state is cleared
            // so the new boot cycle isn't immediately suspended by leftovers.
            bus.ime = false;
            bus.ie = 0;
            bus.if_ = 0;
            bus.halted = false;
            bus.stopped = false;
            // Real BIOS sets POSTFLG to 1 after the boot sequence runs, so
            // cart code can distinguish a SoftReset (POSTFLG=1) from a cold
            // power-on (POSTFLG=0).
            bus.postflg = 1;
            cpu.flush_pipeline(bus);
            // Real BIOS SoftReset: ~200 cycles for 0x200-byte clear plus setup.
            bus.tick(200);
            true
        }
        0x01 => {
            // RegisterRamReset
            let flags = cpu.r[0];
            if flags & 0x01 != 0 {
                // Clear all of EWRAM (256K). BIOS workspace lives in IWRAM,
                // not EWRAM, so no bytes are reserved here.
                for b in bus.ewram.iter_mut() { *b = 0; }
            }
            if flags & 0x02 != 0 {
                // Clear IWRAM (32K, skip last 0x200 bytes for stack)
                for b in bus.iwram[..0x7E00].iter_mut() { *b = 0; }
            }
            if flags & 0x04 != 0 {
                // Clear palette
                for b in bus.ppu.palette.iter_mut() { *b = 0; }
            }
            if flags & 0x08 != 0 {
                // Clear VRAM
                for b in bus.ppu.vram.iter_mut() { *b = 0; }
            }
            if flags & 0x10 != 0 {
                // Clear OAM
                for b in bus.ppu.oam.iter_mut() { *b = 0; }
            }
            if flags & 0x20 != 0 {
                // Reset SIO/Multiboot — TODO
            }
            if flags & 0x40 != 0 {
                // Reset Sound
                bus.apu.reset();
            }
            if flags & 0x80 != 0 {
                // Reset all other IO regs (everything except SIO and sound).
                // PPU display + scroll + window + blend + affine.
                bus.ppu.dispcnt = 0x0080;
                bus.ppu.dispstat = 0;
                for i in 0..4 { bus.ppu.bgcnt[i] = 0; bus.ppu.bghofs[i] = 0; bus.ppu.bgvofs[i] = 0; }
                bus.ppu.winh = [0; 2];
                bus.ppu.winv = [0; 2];
                bus.ppu.winin = 0;
                bus.ppu.winout = 0;
                bus.ppu.mosaic = 0;
                bus.ppu.bldcnt = 0;
                bus.ppu.bldalpha = 0;
                bus.ppu.bldy = 0;
                bus.ppu.bg2pa = 0x0100; bus.ppu.bg2pb = 0; bus.ppu.bg2pc = 0; bus.ppu.bg2pd = 0x0100;
                bus.ppu.bg3pa = 0x0100; bus.ppu.bg3pb = 0; bus.ppu.bg3pc = 0; bus.ppu.bg3pd = 0x0100;
                bus.ppu.bg2x = 0; bus.ppu.bg2y = 0;
                bus.ppu.bg3x = 0; bus.ppu.bg3y = 0;
                bus.ppu.bg2x_internal = 0; bus.ppu.bg2y_internal = 0;
                bus.ppu.bg3x_internal = 0; bus.ppu.bg3y_internal = 0;
                bus.dma.reset();
                bus.timers.reset();
                // Interrupt control + WAITCNT + keypad
                bus.ie = 0;
                bus.if_ = 0;
                bus.ime = false;
                bus.waitcnt = 0;
                bus.keypad.cnt = 0;
            }
            // Approximate BIOS dispatch — actual cycles depend on which flags
            // were set (RAM clears can be expensive). Use a conservative
            // baseline; large RAM clears scale via bus.tick proportionally.
            bus.tick(50);
            true
        }
        0x02 => {
            // Halt: just set CPU halted. Real BIOS writes HALTCNT only — IME is
            // the user's responsibility. Approximate BIOS dispatch overhead
            // (real BIOS Halt is roughly ~20 cycles: SVC entry, push/pop,
            // STRB to HALTCNT, return).
            bus.halted = true;
            bus.tick(20);
            halt_spin_and_dispatch(cpu, bus, 0xFFFF);
            true
        }
        0x03 => {
            // Stop: enter low-power mode. CPU stays halted until a KEYPAD or
            // GAMEPAK IRQ occurs (we approximate via the standard halt-wake).
            bus.stopped = true;
            bus.halted = true;
            bus.tick(20);
            halt_spin_and_dispatch(cpu, bus, 0xFFFF);
            true
        }
        0x27 => {
            // CustomHalt: write r2's low byte to HALTCNT (controls Halt/Stop).
            // Both Halt and Stop modes put the CPU in halted state — Stop
            // additionally restricts wake sources but our halt-wake (any
            // IE-matched IRQ) is a close-enough approximation.
            let val = cpu.r[2] as u8;
            bus.halted = true;
            if val & 0x80 != 0 {
                bus.stopped = true;
            }
            bus.tick(20);
            halt_spin_and_dispatch(cpu, bus, 0xFFFF);
            true
        }
        0x06 => {
            // Div: r0 = r0 / r1, r1 = r0 % r1, r3 = abs(quotient).
            // Real BIOS Div is ~200-300 cycles; approximate ~120 to avoid HLE
            // running effectively free relative to real hardware.
            let n = cpu.r[0] as i32;
            let d = cpu.r[1] as i32;
            if d == 0 { return false; } // BIOS does some special handling — fall through
            let q = n.wrapping_div(d);
            let r = n.wrapping_rem(d);
            cpu.r[0] = q as u32;
            cpu.r[1] = r as u32;
            cpu.r[3] = (q.wrapping_abs()) as u32;
            bus.tick(120);
            true
        }
        0x07 => {
            // DivArm: r0/r1 with args swapped (r0 = denom, r1 = num)
            let n = cpu.r[1] as i32;
            let d = cpu.r[0] as i32;
            if d == 0 { return false; }
            let q = n.wrapping_div(d);
            let r = n.wrapping_rem(d);
            cpu.r[0] = q as u32;
            cpu.r[1] = r as u32;
            cpu.r[3] = (q.wrapping_abs()) as u32;
            bus.tick(120);
            true
        }
        0x04 | 0x05 => {
            // IntrWait / VBlankIntrWait — block until a matching IRQ fires.
            // r0 = clear flag; r1 = wait bitmask. SWI 0x05 = IntrWait(1, 1).
            let mask = if num == 0x05 { 1u16 } else { cpu.r[1] as u16 };
            // Empty mask is degenerate (would loop forever) — return immediately.
            if mask == 0 { return true; }
            let clear = num == 0x05 || cpu.r[0] != 0;
            bus.ime = true;
            let bif_addr = 0x0300_7FF8u32;
            // Approximate BIOS IntrWait setup overhead before the halt loop
            // (read IF, set up wait, etc.).
            bus.tick(30);
            // If not clearing pre-existing flags, return immediately on match.
            if !clear {
                let cur = bus.read16(bif_addr);
                if cur & mask != 0 {
                    bus.write16(bif_addr, cur & !mask);
                    return true;
                }
            } else {
                let cur = bus.read16(bif_addr);
                bus.write16(bif_addr, cur & !mask);
            }
            bus.halted = true;
            halt_spin_and_dispatch(cpu, bus, mask);
            true
        }
        0x0D => {
            // GetBiosChecksum: returns the BIOS CRC. Standard BIOS = 0xBAAE187F.
            // Real BIOS computes the checksum (~3 cycles per BIOS word, ~16K words).
            cpu.r[0] = 0xBAAE_187F;
            bus.tick(40000);
            true
        }
        0x0E => {
            // BgAffineSet: r0 = src ptr, r1 = dst ptr, r2 = count.
            // src struct (20 bytes): cx s32, cy s32, dx s16, dy s16, sx s16,
            // sy s16, alpha u16, pad u16.
            // dst struct (16 bytes): pa s16, pb s16, pc s16, pd s16,
            // sx_out s32, sy_out s32.
            let mut src = cpu.r[0];
            let mut dst = cpu.r[1];
            let count = cpu.r[2];
            for _ in 0..count {
                let cx = bus.read32(src) as i32;
                let cy = bus.read32(src.wrapping_add(4)) as i32;
                let dx = bus.read16(src.wrapping_add(8)) as i16 as i32;
                let dy = bus.read16(src.wrapping_add(10)) as i16 as i32;
                let sx = bus.read16(src.wrapping_add(12)) as i16 as i32;
                let sy = bus.read16(src.wrapping_add(14)) as i16 as i32;
                let alpha = (bus.read16(src.wrapping_add(16)) >> 8) as u8;
                let cos_a = cos14(alpha);
                let sin_a = sin14(alpha);
                let pa = ((cos_a * sx) >> 14) as i16;
                let pb = ((-sin_a * sx) >> 14) as i16;
                let pc = ((sin_a * sy) >> 14) as i16;
                let pd = ((cos_a * sy) >> 14) as i16;
                let sx_out = cx - (pa as i32 * dx + pb as i32 * dy);
                let sy_out = cy - (pc as i32 * dx + pd as i32 * dy);
                bus.write16(dst, pa as u16);
                bus.write16(dst.wrapping_add(2), pb as u16);
                bus.write16(dst.wrapping_add(4), pc as u16);
                bus.write16(dst.wrapping_add(6), pd as u16);
                bus.write32(dst.wrapping_add(8), sx_out as u32);
                bus.write32(dst.wrapping_add(12), sy_out as u32);
                src = src.wrapping_add(20);
                dst = dst.wrapping_add(16);
            }
            // ~150 cycles per matrix in real BIOS (mostly the sin/cos lookup
            // and matrix multiply).
            bus.tick(count * 150);
            true
        }
        0x0F => {
            // ObjAffineSet: r0 = src ptr, r1 = dst ptr, r2 = count, r3 = stride.
            // src struct (8 bytes): sx s16, sy s16, alpha u16, pad u16.
            // dst entries are pa, pb, pc, pd at stride bytes apart (2 for OAM
            // matrix layout, 8 for linear).
            let mut src = cpu.r[0];
            let mut dst = cpu.r[1];
            let count = cpu.r[2];
            let stride = cpu.r[3];
            for _ in 0..count {
                let sx = bus.read16(src) as i16 as i32;
                let sy = bus.read16(src.wrapping_add(2)) as i16 as i32;
                let alpha = (bus.read16(src.wrapping_add(4)) >> 8) as u8;
                let cos_a = cos14(alpha);
                let sin_a = sin14(alpha);
                let pa = ((cos_a * sx) >> 14) as i16;
                let pb = ((-sin_a * sx) >> 14) as i16;
                let pc = ((sin_a * sy) >> 14) as i16;
                let pd = ((cos_a * sy) >> 14) as i16;
                bus.write16(dst, pa as u16);
                bus.write16(dst.wrapping_add(stride), pb as u16);
                bus.write16(dst.wrapping_add(stride * 2), pc as u16);
                bus.write16(dst.wrapping_add(stride * 3), pd as u16);
                src = src.wrapping_add(8);
                dst = dst.wrapping_add(stride * 4);
            }
            // ~50 cycles per matrix in real BIOS.
            bus.tick(count * 50);
            true
        }
        0x09 => {
            // ArcTan: r0 = arctan(r0). Input is signed Q14 (1+1+14 fixed).
            // Output is signed Q14, range ±π/2 mapped to ±0x4000.
            // Polynomial approximation matching real BIOS behavior.
            let x = cpu.r[0] as i32 as i16 as i32;
            let a = -((x * x) >> 14);
            let mut b: i32 = 0xA9;
            b = ((b * a) >> 14) + 0x390;
            b = ((b * a) >> 14) + 0x91C;
            b = ((b * a) >> 14) + 0xFB6;
            b = ((b * a) >> 14) + 0x16AA;
            b = ((b * a) >> 14) + 0x2081;
            b = ((b * a) >> 14) + 0x3651;
            b = ((b * a) >> 14) + 0xA2F9;
            let result = (x * b) >> 16;
            cpu.r[0] = (result as i16) as u32;
            bus.tick(80);
            true
        }
        0x0A => {
            // ArcTan2: r0 = atan2(r1, r0). Returns 16-bit value mapping 0..2π
            // to 0..0xFFFF.
            let x = cpu.r[0] as i32 as i16 as i32;
            let y = cpu.r[1] as i32 as i16 as i32;
            let result: u32 = if y == 0 {
                if x < 0 { 0x8000 } else { 0 }
            } else if x == 0 {
                if y < 0 { 0xC000 } else { 0x4000 }
            } else {
                // Compute helper arctan within ArcTan semantics
                let arctan = |val: i32| -> i32 {
                    let a = -((val * val) >> 14);
                    let mut b: i32 = 0xA9;
                    b = ((b * a) >> 14) + 0x390;
                    b = ((b * a) >> 14) + 0x91C;
                    b = ((b * a) >> 14) + 0xFB6;
                    b = ((b * a) >> 14) + 0x16AA;
                    b = ((b * a) >> 14) + 0x2081;
                    b = ((b * a) >> 14) + 0x3651;
                    b = ((b * a) >> 14) + 0xA2F9;
                    (val * b) >> 16
                };
                if x.abs() > y.abs() {
                    let q = (y << 14) / x;
                    let at = arctan(q) & 0xFFFF;
                    if x < 0 {
                        (0x8000 + at as u32) & 0xFFFF
                    } else if y < 0 {
                        (0x10000 + at as u32) & 0xFFFF
                    } else {
                        at as u32
                    }
                } else {
                    let q = (x << 14) / y;
                    let at = arctan(q) & 0xFFFF;
                    if y < 0 {
                        (0xC000_i32 - at) as u32 & 0xFFFF
                    } else {
                        (0x4000 - at) as u32 & 0xFFFF
                    }
                }
            };
            cpu.r[0] = result;
            bus.tick(150);
            true
        }
        0x08 => {
            // Sqrt: r0 = isqrt(r0) (Newton's method for integer sqrt).
            // Real BIOS Sqrt is ~50 cycles for typical inputs.
            let n = cpu.r[0] as u64;
            if n == 0 {
                cpu.r[0] = 0;
            } else {
                let mut x = n;
                let mut y = (x + 1) / 2;
                while y < x {
                    x = y;
                    y = (x + n / x) / 2;
                }
                cpu.r[0] = x as u32;
            }
            bus.tick(50);
            true
        }
        0x0B => {
            // CpuSet: copy/fill, halfword/word at a time
            let mut src = cpu.r[0];
            let mut dst = cpu.r[1];
            let len_mode = cpu.r[2];
            let count = (len_mode & 0x1FFFFF) as u32;
            let fill = len_mode & (1 << 24) != 0;
            let word = len_mode & (1 << 26) != 0;
            if word {
                if fill {
                    let v = bus.read32(src & !3);
                    for _ in 0..count {
                        bus.write32(dst & !3, v);
                        dst = dst.wrapping_add(4);
                    }
                } else {
                    for _ in 0..count {
                        let v = bus.read32(src & !3);
                        bus.write32(dst & !3, v);
                        src = src.wrapping_add(4);
                        dst = dst.wrapping_add(4);
                    }
                }
            } else {
                if fill {
                    let v = bus.read16(src & !1);
                    for _ in 0..count {
                        bus.write16(dst & !1, v);
                        dst = dst.wrapping_add(2);
                    }
                } else {
                    for _ in 0..count {
                        let v = bus.read16(src & !1);
                        bus.write16(dst & !1, v);
                        src = src.wrapping_add(2);
                        dst = dst.wrapping_add(2);
                    }
                }
            }
            // Approximate BIOS CpuSet timing — real BIOS does LDR+STR+inc+loop
            // per unit (~6-8 cycles for word, ~5-6 for halfword in THUMB).
            bus.tick(count * 6);
            true
        }
        0x0C => {
            // CpuFastSet: copy/fill 32 bytes (8 words) at a time. Count is
            // rounded up to a multiple of 8 (real BIOS pads non-multiples).
            let mut src = cpu.r[0];
            let mut dst = cpu.r[1];
            let len_mode = cpu.r[2];
            let count = (((len_mode & 0x1FFFFF) as u32) + 7) & !7;
            let fill = len_mode & (1 << 24) != 0;
            if fill {
                let v = bus.read32(src & !3);
                for _ in 0..count {
                    bus.write32(dst & !3, v);
                    dst = dst.wrapping_add(4);
                }
            } else {
                for _ in 0..count {
                    let v = bus.read32(src & !3);
                    bus.write32(dst & !3, v);
                    src = src.wrapping_add(4);
                    dst = dst.wrapping_add(4);
                }
            }
            // Approximate real BIOS CpuFastSet timing — uses LDMIA/STMIA with
            // 8 registers per iteration. Roughly ~4 cycles per word in IWRAM,
            // higher for slower regions, so this is a midpoint estimate.
            bus.tick(count * 4);
            true
        }
        0x10 => {
            // BitUnPack: r0=src, r1=dst, r2=ptr to BitUnPackInfo struct
            // BitUnPackInfo: u16 source_size, u8 source_unit_width, u8 dest_unit_width,
            //                u32 data_offset
            let src = cpu.r[0];
            let dst = cpu.r[1];
            let info = cpu.r[2];
            let source_size = bus.read16(info & !1) as u32;
            let source_width = bus.read8(info.wrapping_add(2));
            let dest_width = bus.read8(info.wrapping_add(3));
            let dat_off_raw = bus.read32(info.wrapping_add(4) & !3);
            let data_offset = dat_off_raw & 0x7FFF_FFFF;
            let zero_data_flag = dat_off_raw & 0x8000_0000 != 0;
            let mut buffer = 0u32;
            let mut buffer_bits = 0u32;
            let mut sp = src;
            let mut dp = dst;
            let mut consumed = 0u32;
            while consumed < source_size {
                let b = bus.read8(sp) as u32;
                sp = sp.wrapping_add(1);
                consumed += 1;
                let mut bits_processed = 0;
                while bits_processed < 8 {
                    let unit = (b >> bits_processed) & ((1u32 << source_width) - 1);
                    bits_processed += source_width as u32;
                    let dest_unit: u32 = if unit != 0 || zero_data_flag {
                        unit + data_offset
                    } else {
                        0
                    };
                    buffer |= dest_unit << buffer_bits;
                    buffer_bits += dest_width as u32;
                    if buffer_bits >= 32 {
                        bus.write32(dp & !3, buffer);
                        dp = dp.wrapping_add(4);
                        buffer = 0;
                        buffer_bits = 0;
                    }
                }
            }
            if buffer_bits > 0 {
                bus.write32(dp & !3, buffer);
            }
            // BitUnPack: ~10 cycles per source byte (scaling).
            bus.tick(source_size * 10);
            true
        }
        0x14 | 0x15 => {
            // RLUnCompWRAM (0x14) / RLUnCompVRAM (0x15)
            let src = cpu.r[0];
            let dst = cpu.r[1];
            let halfword_dst = num == 0x15;
            let header = bus.read32(src & !3);
            let dec_size = header >> 8;
            let mut sp = src.wrapping_add(4);
            let mut dp = dst;
            let mut written: u32 = 0;
            let mut hbuf: u16 = 0;
            let mut hbuf_count: u32 = 0;
            while written < dec_size {
                let flag = bus.read8(sp);
                sp = sp.wrapping_add(1);
                let n = (flag & 0x7F) as u32;
                let compressed = flag & 0x80 != 0;
                let count = if compressed { n + 3 } else { n + 1 };
                if compressed {
                    let b = bus.read8(sp);
                    sp = sp.wrapping_add(1);
                    for _ in 0..count {
                        if written >= dec_size { break; }
                        if halfword_dst {
                            hbuf |= (b as u16) << (hbuf_count * 8);
                            hbuf_count += 1;
                            if hbuf_count == 2 {
                                bus.write16(dp.wrapping_sub(1) & !1, hbuf);
                                hbuf = 0;
                                hbuf_count = 0;
                            }
                            dp = dp.wrapping_add(1);
                        } else {
                            bus.write8(dp, b);
                            dp = dp.wrapping_add(1);
                        }
                        written += 1;
                    }
                } else {
                    for _ in 0..count {
                        if written >= dec_size { break; }
                        let b = bus.read8(sp);
                        sp = sp.wrapping_add(1);
                        if halfword_dst {
                            hbuf |= (b as u16) << (hbuf_count * 8);
                            hbuf_count += 1;
                            if hbuf_count == 2 {
                                bus.write16(dp.wrapping_sub(1) & !1, hbuf);
                                hbuf = 0;
                                hbuf_count = 0;
                            }
                            dp = dp.wrapping_add(1);
                        } else {
                            bus.write8(dp, b);
                            dp = dp.wrapping_add(1);
                        }
                        written += 1;
                    }
                }
            }
            if halfword_dst && hbuf_count > 0 {
                bus.write16(dp.wrapping_sub(1) & !1, hbuf);
            }
            // RLUnComp: ~5 cycles per output byte.
            bus.tick(dec_size * 5);
            true
        }
        0x11 | 0x12 => {
            // LZ77UnCompWRAM (0x11) / LZ77UnCompVRAM (0x12)
            // Both decompress LZ77 — diff is byte vs halfword writes
            let src = cpu.r[0];
            let dst = cpu.r[1];
            let halfword_dst = num == 0x12;
            // Header: 32-bit word at src.
            // bits 0-3: data type (1=8-bit, 2=16-bit unused?)
            // bits 4-7: padding
            // bits 8-31: decompressed size
            let header = bus.read32(src & !3);
            let dec_size = header >> 8;
            let mut sp = src.wrapping_add(4);
            let mut dp = dst;
            let mut written: u32 = 0;
            // For halfword-only dest, buffer 2 bytes at a time
            let mut hbuf: u16 = 0;
            let mut hbuf_count: u32 = 0;
            while written < dec_size {
                let flags = bus.read8(sp);
                sp = sp.wrapping_add(1);
                for bit in 0..8 {
                    if written >= dec_size { break; }
                    if flags & (0x80 >> bit) != 0 {
                        // Compressed: 16-bit reference. byte0_high4 = num-3 (count), byte0_low4|byte1 = displacement-1
                        let b0 = bus.read8(sp);
                        let b1 = bus.read8(sp.wrapping_add(1));
                        sp = sp.wrapping_add(2);
                        let n = ((b0 >> 4) as u32) + 3;
                        let disp = (((b0 as u32) & 0xF) << 8) | (b1 as u32);
                        let back = disp + 1;
                        for _ in 0..n {
                            if written >= dec_size { break; }
                            // Read previous byte from output. In halfword_dst
                            // mode the most-recent byte may still be in `hbuf`
                            // (not yet flushed to VRAM); fetch from hbuf in
                            // that case so back=1 references read the right
                            // byte rather than stale memory.
                            let read_addr = dp.wrapping_sub(back);
                            let b = if halfword_dst && hbuf_count == 1 && read_addr == dp.wrapping_sub(1) {
                                hbuf as u8
                            } else {
                                bus.read8(read_addr)
                            };
                            if halfword_dst {
                                hbuf |= (b as u16) << (hbuf_count * 8);
                                hbuf_count += 1;
                                if hbuf_count == 2 {
                                    bus.write16(dp.wrapping_sub(1) & !1, hbuf);
                                    hbuf = 0;
                                    hbuf_count = 0;
                                }
                                dp = dp.wrapping_add(1);
                            } else {
                                bus.write8(dp, b);
                                dp = dp.wrapping_add(1);
                            }
                            written += 1;
                        }
                    } else {
                        // Literal byte
                        let b = bus.read8(sp);
                        sp = sp.wrapping_add(1);
                        if halfword_dst {
                            hbuf |= (b as u16) << (hbuf_count * 8);
                            hbuf_count += 1;
                            if hbuf_count == 2 {
                                bus.write16(dp.wrapping_sub(1) & !1, hbuf);
                                hbuf = 0;
                                hbuf_count = 0;
                            }
                            dp = dp.wrapping_add(1);
                        } else {
                            bus.write8(dp, b);
                            dp = dp.wrapping_add(1);
                        }
                        written += 1;
                    }
                }
            }
            // Flush remaining halfword if needed
            if halfword_dst && hbuf_count > 0 {
                bus.write16(dp.wrapping_sub(1) & !1, hbuf);
            }
            // LZ77UnComp: ~12 cycles per output byte.
            bus.tick(dec_size * 12);
            true
        }
        0x13 => {
            // HuffUnComp: r0 = src ptr, r1 = dst ptr.
            // Header u32: bits 0-3 = chunk size (4 or 8 bits per output unit),
            // bits 8-31 = decompressed size in bytes.
            let src = cpu.r[0];
            let dst = cpu.r[1];
            let header = bus.read32(src & !3);
            let chunk_bits = (header & 0xF) as u32;
            let dec_size = (header >> 8) as u32;
            let chunks_per_word = 32 / chunk_bits.max(1);
            let chunk_mask = (1u32 << chunk_bits) - 1;
            // Tree starts at src+4. First byte = (tree_bytes/2) - 1, so tree
            // table spans (tree_size+1)*2 bytes from src+5.
            let tree_size_byte = bus.read8(src.wrapping_add(4)) as u32;
            let bitstream_start = src.wrapping_add(4 + (tree_size_byte + 1) * 2);
            // Snapshot the tree into a local buffer to make traversal cheap.
            let tree_len = ((tree_size_byte + 1) * 2) as usize;
            let mut tree = vec![0u8; tree_len.max(2)];
            for i in 0..tree_len {
                tree[i] = bus.read8(src.wrapping_add(5 + i as u32));
            }
            // Root is tree[1] (first byte of root pair after the size byte;
            // tree_size byte at offset 0 of `tree` buffer is the size, but
            // we sliced from src+5 so tree[0] is actually the first node...
            // wait: we copied from src+5 onwards, so tree[0] = first node of
            // root pair. Actually the root is the first internal node at the
            // start of the tree data (position 0 in our buffer).
            let mut node_idx: usize = 0;
            let mut node = tree[node_idx];
            let mut bp = bitstream_start;
            let mut written: u32 = 0;
            let mut chunks_in_word: u32 = 0;
            let mut out_word: u32 = 0;
            let mut bit_count: u32 = 0;
            let mut current_bits: u32 = 0;
            let mut current_byte_count: u32 = 0;
            // Process bitstream a 32-bit word at a time.
            loop {
                if written >= dec_size { break; }
                if bit_count == 0 {
                    current_bits = bus.read32(bp & !3);
                    bp = bp.wrapping_add(4);
                    bit_count = 32;
                }
                // Take MSB first
                let bit = (current_bits >> 31) & 1;
                current_bits <<= 1;
                bit_count -= 1;
                // Compute child position. children_pair = ((node_idx & ~1) +
                // ((node & 0x3F) + 1) * 2). Children offset relative to tree
                // base.
                let pair = (node_idx & !1) + ((node as usize & 0x3F) + 1) * 2;
                let child_idx = pair + (bit as usize);
                let leaf_flag = if bit == 0 { node & 0x80 } else { node & 0x40 };
                if child_idx >= tree.len() { break; }
                let child = tree[child_idx];
                if leaf_flag != 0 {
                    // Leaf: emit data
                    let symbol = child as u32 & chunk_mask;
                    out_word |= symbol << current_byte_count;
                    current_byte_count += chunk_bits;
                    chunks_in_word += 1;
                    if chunks_in_word >= chunks_per_word {
                        bus.write32(dst.wrapping_add(written) & !3, out_word);
                        out_word = 0;
                        chunks_in_word = 0;
                        current_byte_count = 0;
                        written = written.wrapping_add(4);
                    }
                    node_idx = 0;
                    node = tree[0];
                } else {
                    // Internal node: descend
                    node_idx = child_idx;
                    node = child;
                }
            }
            // Flush any remaining partial word.
            if chunks_in_word > 0 && written < dec_size {
                bus.write32(dst.wrapping_add(written) & !3, out_word);
            }
            // HuffUnComp: ~10 cycles per output byte.
            bus.tick(dec_size * 10);
            true
        }
        0x16 | 0x17 => {
            // Diff8bitUnFilterWRAM (0x16) / Diff8bitUnFilterVRAM (0x17).
            // r0 = src, r1 = dst. Header u32: bit 0-3 = data type (1=8bit),
            // bit 8-31 = decompressed size in bytes.
            let src = cpu.r[0];
            let dst = cpu.r[1];
            let header = bus.read32(src & !3);
            let dec_size = header >> 8;
            let mut prev: u8 = 0;
            // SWI 0x17 destination is VRAM; byte writes there are halfword
            // duplicated, so we buffer pairs into halfwords.
            let halfword_dst = num == 0x17;
            let mut hbuf: u16 = 0;
            let mut hbuf_count: u32 = 0;
            for i in 0..dec_size {
                let b = bus.read8(src.wrapping_add(4 + i));
                let cur = if i == 0 { b } else { prev.wrapping_add(b) };
                prev = cur;
                if halfword_dst {
                    hbuf |= (cur as u16) << (hbuf_count * 8);
                    hbuf_count += 1;
                    if hbuf_count == 2 {
                        bus.write16(dst.wrapping_add(i & !1) & !1, hbuf);
                        hbuf = 0;
                        hbuf_count = 0;
                    }
                } else {
                    bus.write8(dst.wrapping_add(i), cur);
                }
            }
            if halfword_dst && hbuf_count > 0 {
                let off = (dec_size - 1) & !1;
                bus.write16(dst.wrapping_add(off) & !1, hbuf);
            }
            // Diff8bitUnFilter: ~3 cycles per byte.
            bus.tick(dec_size * 3);
            true
        }
        0x18 => {
            // Diff16bitUnFilter. r0 = src, r1 = dst. Header u32: bit 0-3 =
            // data type (2=16bit), bit 8-31 = decompressed size in bytes.
            let src = cpu.r[0];
            let dst = cpu.r[1];
            let header = bus.read32(src & !3);
            let dec_size = header >> 8;
            let mut prev: u16 = 0;
            let count_h = dec_size / 2;
            for i in 0..count_h {
                let b = bus.read16((src.wrapping_add(4 + i * 2)) & !1);
                let cur = if i == 0 { b } else { prev.wrapping_add(b) };
                prev = cur;
                bus.write16(dst.wrapping_add(i * 2) & !1, cur);
            }
            // Diff16bitUnFilter: ~3 cycles per halfword.
            bus.tick(count_h * 3);
            true
        }
        _ => false,
    }
}

// Format 18: Unconditional branch
fn fmt18(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let off11 = (op & 0x7FF) as u32;
    let mut off = off11 << 1;
    if off & 0x800 != 0 { off |= 0xFFFF_F000; }
    cpu.r[15] = cpu.r[15].wrapping_add(off);
    cpu.flush_pipeline(bus);
    3
}

// Format 19: Long branch with link
fn fmt19(cpu: &mut Cpu, bus: &mut Bus, op: u16) -> u32 {
    let h = op & 0x0800 != 0;
    let off11 = (op & 0x7FF) as u32;
    if !h {
        // High part
        let mut off = off11 << 12;
        if off & 0x40_0000 != 0 { off |= 0xFF80_0000; }
        cpu.r[14] = cpu.r[15].wrapping_add(off);
        1
    } else {
        let lr = cpu.r[14];
        let new_pc = lr.wrapping_add(off11 << 1);
        let return_lr = cpu.r[15].wrapping_sub(2) | 1;
        cpu.r[14] = return_lr;
        cpu.r[15] = new_pc;
        cpu.flush_pipeline(bus);
        3
    }
}
