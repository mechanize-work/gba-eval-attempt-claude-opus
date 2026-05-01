// Native test harness — runs a ROM and dumps a frame as PPM.
//
// Usage: runner <rom> <frames> [out.ppm]
use gba_emu::gba::Gba;
use std::env;
use std::fs;
use std::io::Write;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: runner <rom> <frames> [out.ppm]");
        std::process::exit(1);
    }
    let rom = fs::read(&args[1]).unwrap();
    let frames: u32 = args[2].parse().unwrap();
    let out = args.get(3).cloned();

    let mut gba = Gba::new(rom);
    gba.reset();
    let mut fb = Box::new([0xFF000000u32; 240 * 160]);
    let mut audio: Vec<i16> = Vec::with_capacity(2048);
    let trace_user_irq = env::var("TRACE_USER_IRQ").is_ok();
    if trace_user_irq {
        let limit: usize = env::var("TRACE_USER_IRQ").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000_000);
        let mut last_in_irq = false;
        let mut entered_user = false;
        let mut trace_count = 0u32;
        for _ in 0..limit {
            let pc = gba.cpu.r[15];
            let cpsr = gba.cpu.cpsr;
            let real_pc = pc.wrapping_sub(if cpsr & 0x20 != 0 { 4 } else { 8 });
            // Check IRQ mode (mode bits = 0x12)
            let in_irq = cpsr & 0x1F == 0x12;
            if !last_in_irq && in_irq {
                eprintln!("[t] enter IRQ exception at PC={:08x}", real_pc);
                trace_count = 100;
                entered_user = false;
            }
            // Check entered user handler at 0x03000EF8
            if real_pc >= 0x03000000 && real_pc < 0x04000000 {
                if !entered_user {
                    eprintln!("[t] user IRQ handler entered at PC={:08x}", real_pc);
                    entered_user = true;
                }
            }
            if trace_count > 0 {
                eprintln!("    PC={:08x} CPSR={:08x} R0={:08x} R1={:08x} R2={:08x} R12={:08x} R13={:08x} R14={:08x}",
                    real_pc, cpsr, gba.cpu.r[0], gba.cpu.r[1], gba.cpu.r[2], gba.cpu.r[12], gba.cpu.r[13], gba.cpu.r[14]);
                trace_count -= 1;
            }
            last_in_irq = in_irq;
            gba.cpu.step(&mut gba.bus);
        }
        return;
    }
    let trace = env::var("TRACE_PC").is_ok();
    if trace {
        let limit: usize = env::var("TRACE_PC").ok().and_then(|v| v.parse().ok()).unwrap_or(200);
        let mut last_pc = 0u32;
        for i in 0..limit {
            let pc = gba.cpu.r[15];
            let cpsr = gba.cpu.cpsr;
            let real_pc = pc.wrapping_sub(if cpsr & 0x20 != 0 { 4 } else { 8 });
            let jump = if last_pc != 0 {
                let d = (real_pc as i32).wrapping_sub(last_pc as i32).abs();
                d > 0x10000
            } else { false };
            if (i > 160230 && i < 160260) || jump || i < 30 || i % 1000 == 0 {
                eprintln!("[{}] PC={:08x} CPSR={:08x} R0={:08x} R1={:08x} R2={:08x} R3={:08x} R4={:08x} R5={:08x} R12={:08x} R13={:08x} R14={:08x}",
                    i, real_pc, cpsr, gba.cpu.r[0], gba.cpu.r[1], gba.cpu.r[2], gba.cpu.r[3],
                    gba.cpu.r[4], gba.cpu.r[5],
                    gba.cpu.r[12], gba.cpu.r[13], gba.cpu.r[14]);
            }
            last_pc = real_pc;
            gba.cpu.step(&mut gba.bus);
        }
        return;
    }
    for fi in 0..frames {
        audio.clear();
        gba.run_frame(&mut fb, &mut audio);
        if env::var("DEBUG_REGS").is_ok() {
            let p = &gba.bus.ppu;
            let vram_nz = p.vram.iter().filter(|&&b| b != 0).count();
            let pal_nz = p.palette.iter().filter(|&&b| b != 0).count();
            let oam_nz = p.oam.iter().filter(|&&b| b != 0).count();
            // Read 0x03007FF8 (BIOS IRQ flag) and 0x03007FFC (user IRQ handler ptr)
            let irq_flag = u32::from_le_bytes(gba.bus.iwram[0x7FF8..0x7FFC].try_into().unwrap());
            let irq_handler = u32::from_le_bytes(gba.bus.iwram[0x7FFC..0x8000].try_into().unwrap());
            eprintln!("frame {}: dispcnt={:04x} dispstat={:04x} ie={:04x} if={:04x} ime={} halted={} pc={:08x} ifl={:08x} ihp={:08x} vnz={} pnz={} onz={}",
                fi, p.dispcnt, p.dispstat, gba.bus.ie, gba.bus.if_, gba.bus.ime, gba.bus.halted, gba.cpu.r[15], irq_flag, irq_handler, vram_nz, pal_nz, oam_nz);
        }
    }
    if let Some(path) = out {
        let mut f = fs::File::create(path).unwrap();
        writeln!(f, "P6\n240 160\n255").unwrap();
        for p in fb.iter() {
            // 0xAABBGGRR
            let r = (*p & 0xFF) as u8;
            let g = ((*p >> 8) & 0xFF) as u8;
            let b = ((*p >> 16) & 0xFF) as u8;
            f.write_all(&[r, g, b]).unwrap();
        }
    }
    eprintln!("done ({} frames)", frames);
}
