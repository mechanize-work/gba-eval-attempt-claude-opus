use gba_emu::gba::Gba;
use std::fs;

fn main() {
    let rom = fs::read("/task/dev-roms/anguna.gba").unwrap();
    let mut gba = Gba::new(rom);
    gba.reset();
    let mut fb = Box::new([0xFF000000u32; 240 * 160]);
    let mut audio: Vec<i16> = Vec::with_capacity(2048);
    
    for fi in 0..30 {
        let target = gba.bus.ppu.frame_counter.wrapping_add(1);
        let mut safety = 5_000_000u32;
        while gba.bus.ppu.frame_counter != target && safety > 0 {
            gba.cpu.step(&mut gba.bus);
            safety -= 1;
        }
        if fi < 5 || fi == 29 {
            eprintln!("f{}: timer ctrl: t0={:04x} t1={:04x} t2={:04x} t3={:04x} cnt: t0={:04x} t1={:04x} reload: t0={:04x} t1={:04x}",
                fi, gba.bus.timers.t[0].control, gba.bus.timers.t[1].control,
                gba.bus.timers.t[2].control, gba.bus.timers.t[3].control,
                gba.bus.timers.t[0].counter, gba.bus.timers.t[1].counter,
                gba.bus.timers.t[0].reload, gba.bus.timers.t[1].reload);
            eprintln!("  apu: cnt_l={:04x} cnt_h={:04x} cnt_x={:04x} bias={:04x} fifo_a={} fifo_b={}",
                gba.bus.apu.soundcnt_l, gba.bus.apu.soundcnt_h, gba.bus.apu.soundcnt_x, gba.bus.apu.soundbias,
                0, 0);
        }
        let _ = (fb.as_mut(), audio.len());
    }
}
