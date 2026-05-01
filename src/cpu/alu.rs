use super::{Cpu, FLAG_C, FLAG_N, FLAG_V, FLAG_Z};

pub fn set_nz(cpu: &mut Cpu, v: u32) {
    cpu.set_flag(FLAG_N, v & 0x8000_0000 != 0);
    cpu.set_flag(FLAG_Z, v == 0);
}

pub fn add_with_carry(a: u32, b: u32, ci: u32) -> (u32, bool, bool) {
    let r = (a as u64) + (b as u64) + (ci as u64);
    let carry = r > 0xFFFF_FFFF;
    let r32 = r as u32;
    let v = (!(a ^ b) & (a ^ r32)) & 0x8000_0000 != 0;
    (r32, carry, v)
}

pub fn sub_with_borrow(a: u32, b: u32, bin: u32) -> (u32, bool, bool) {
    // a - b - (1 - bin)
    let (r, c, v) = add_with_carry(a, !b, bin);
    (r, c, v)
}

/// Logical shifter — returns (result, shifter_carry_out)
/// `imm` is true for register-imm shift form (matters for #0 cases).
pub fn shift(typ: u32, val: u32, amount: u32, c_in: bool, imm: bool) -> (u32, bool) {
    match typ & 3 {
        0 => {
            // LSL
            if amount == 0 {
                (val, c_in)
            } else if amount < 32 {
                (val << amount, (val >> (32 - amount)) & 1 != 0)
            } else if amount == 32 {
                (0, val & 1 != 0)
            } else {
                (0, false)
            }
        }
        1 => {
            // LSR
            let amt = if amount == 0 && imm { 32 } else { amount };
            if amt == 0 {
                (val, c_in)
            } else if amt < 32 {
                (val >> amt, (val >> (amt - 1)) & 1 != 0)
            } else if amt == 32 {
                (0, val & 0x8000_0000 != 0)
            } else {
                (0, false)
            }
        }
        2 => {
            // ASR
            let amt = if amount == 0 && imm { 32 } else { amount };
            if amt == 0 {
                (val, c_in)
            } else if amt < 32 {
                let r = ((val as i32) >> amt) as u32;
                (r, (val >> (amt - 1)) & 1 != 0)
            } else {
                let r = if val & 0x8000_0000 != 0 { 0xFFFF_FFFF } else { 0 };
                (r, val & 0x8000_0000 != 0)
            }
        }
        3 => {
            // ROR / RRX
            if amount == 0 {
                if imm {
                    // RRX
                    let r = ((c_in as u32) << 31) | (val >> 1);
                    (r, val & 1 != 0)
                } else {
                    (val, c_in)
                }
            } else {
                let amt = amount & 31;
                if amt == 0 {
                    (val, val & 0x8000_0000 != 0)
                } else {
                    let r = val.rotate_right(amt);
                    (r, (val >> (amt - 1)) & 1 != 0)
                }
            }
        }
        _ => unreachable!(),
    }
}
