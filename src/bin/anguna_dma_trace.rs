use gba_emu::gba::Gba;
use std::fs;
fn main() {
    let rom = fs::read("/task/dev-roms/anguna.gba").unwrap();
    let mut gba = Gba::new(rom);
    gba.reset();
    let mut fb = Box::new([0xFF000000u32; 240 * 160]);
    let mut audio: Vec<i16> = Vec::with_capacity(2048);
    let mut last_active = [false; 4];
    let mut dma_count = [0u32; 4];
    
    for fi in 0..30 {
        let target = gba.bus.ppu.frame_counter.wrapping_add(1);
        let mut safety = 5_000_000u32;
        while gba.bus.ppu.frame_counter != target && safety > 0 {
            for i in 0..4 {
                let active = gba.bus.dma.ch[i].active;
                if active && !last_active[i] {
                    let c = &gba.bus.dma.ch[i];
                    eprintln!("f{}: DMA{} sad={:08x} dad={:08x} cnt_l={} cnt_h={:04x} src={:08x} dst={:08x} count={}",
                        fi, i, c.sad, c.dad, c.cnt_l, c.cnt_h, c.src, c.dst, c.count);
                    dma_count[i] += 1;
                }
                last_active[i] = active;
            }
            gba.cpu.step(&mut gba.bus);
            safety -= 1;
        }
        let _ = (fb.as_mut(), audio.len());
    }
    eprintln!("Total DMA channels: {:?}", dma_count);
}
