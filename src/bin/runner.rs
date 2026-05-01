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
    let trace = env::var("TRACE_PC").is_ok();
    if trace {
        let limit: usize = env::var("TRACE_PC").ok().and_then(|v| v.parse().ok()).unwrap_or(200);
        let mut last_pc = 0u32;
        for i in 0..limit {
            let pc = gba.cpu.r[15];
            let cpsr = gba.cpu.cpsr;
            let real_pc = pc.wrapping_sub(if cpsr & 0x20 != 0 { 4 } else { 8 });
            // Detect huge jumps
            let jump = if last_pc != 0 {
                let d = (real_pc as i32).wrapping_sub(last_pc as i32).abs();
                d > 0x10000
            } else { false };
            if jump || i < 30 || i % 1000 == 0 {
                eprintln!("[{}] PC={:08x} CPSR={:08x} R0={:08x} R1={:08x} R2={:08x} R12={:08x} R13={:08x} R14={:08x}",
                    i, real_pc, cpsr, gba.cpu.r[0], gba.cpu.r[1], gba.cpu.r[2],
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
            eprintln!("frame {}: dispcnt={:04x} pc={:08x} vcount={}",
                fi, gba.bus.ppu.dispcnt, gba.cpu.r[15], gba.bus.ppu.vcount);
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
