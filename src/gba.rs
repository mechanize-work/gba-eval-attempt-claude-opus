use crate::bus::Bus;
use crate::cpu::Cpu;

pub struct Gba {
    pub cpu: Cpu,
    pub bus: Bus,
}

impl Gba {
    pub fn new(rom: Vec<u8>) -> Self {
        let bus = Bus::new(rom);
        let cpu = Cpu::new();
        Gba { cpu, bus }
    }

    pub fn reset(&mut self) {
        self.bus.reset();
        self.cpu.reset();
        // Don't skip BIOS — start at 0x00000000 in ARM mode and let the
        // BIOS stub set up SP and jump to the cart entry.
    }

    pub fn set_keys(&mut self, k: u32) {
        self.bus.keypad.set_keys(k);
        self.bus.check_keypad_irq();
    }

    pub fn run_frame(&mut self, fb: &mut [u32; 240 * 160], audio: &mut Vec<i16>) {
        // Run until VBlank-end + complete frame.
        // 228 lines × 1232 cycles/line = 280896 cycles per frame.
        let target_frame = self.bus.ppu.frame_counter.wrapping_add(1);
        let mut safety = 5_000_000u32;
        while self.bus.ppu.frame_counter != target_frame && safety > 0 {
            self.cpu.step(&mut self.bus);
            safety -= 1;
        }
        // Copy framebuffer
        fb.copy_from_slice(&self.bus.ppu.framebuffer[..]);
        // Drain audio
        self.bus.apu.drain_into(audio);
    }
}
