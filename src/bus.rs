use crate::apu::Apu;
use crate::dma::DmaController;
use crate::keypad::Keypad;
use crate::ppu::Ppu;
use crate::timer::Timers;

pub const BIOS: &[u8] = include_bytes!("../spec/gba_bios_stub.bin");

pub const IRQ_VBLANK: u16 = 1 << 0;
pub const IRQ_HBLANK: u16 = 1 << 1;
pub const IRQ_VCOUNT: u16 = 1 << 2;
pub const IRQ_TIMER0: u16 = 1 << 3;
pub const IRQ_TIMER1: u16 = 1 << 4;
pub const IRQ_TIMER2: u16 = 1 << 5;
pub const IRQ_TIMER3: u16 = 1 << 6;
pub const IRQ_SERIAL: u16 = 1 << 7;
pub const IRQ_DMA0: u16 = 1 << 8;
pub const IRQ_DMA1: u16 = 1 << 9;
pub const IRQ_DMA2: u16 = 1 << 10;
pub const IRQ_DMA3: u16 = 1 << 11;
pub const IRQ_KEYPAD: u16 = 1 << 12;
pub const IRQ_GAMEPAK: u16 = 1 << 13;

pub struct Bus {
    pub bios: Vec<u8>,
    pub ewram: Box<[u8; 256 * 1024]>,
    pub iwram: Box<[u8; 32 * 1024]>,
    pub rom: Vec<u8>,
    pub sram: Box<[u8; 64 * 1024]>,

    pub ppu: Box<Ppu>,
    pub apu: Apu,
    pub dma: DmaController,
    pub timers: Timers,
    pub keypad: Keypad,

    /// IE register: enabled IRQ sources
    pub ie: u16,
    /// IF register: pending IRQ sources
    pub if_: u16,
    /// IME register
    pub ime: bool,
    /// HALTCNT — true while CPU halted
    pub halted: bool,
    pub stopped: bool,

    /// POSTFLG (0x4000300)
    pub postflg: u8,

    /// WAITCNT
    pub waitcnt: u16,

    /// Internal memory control 0x4000800 — bits 24-27 affect ewram wait, etc.
    pub internal_memory_control: u32,

    /// Last opened bus value (used as default for unmapped reads).
    pub open_bus: u32,

    /// Cycles consumed (for timer / ppu progress when CPU is halted / DMA running).
    pub cycle_remainder: u32,

    /// Scratch counter — total cycles since reset (for diagnostics).
    pub cycles: u64,

    /// Pre-decoded prefetched rom buffer (gamepak prefetch).
    pub prefetch_active: bool,

    /// Last value fetched from BIOS code. Real hardware blocks BIOS reads
    /// from outside BIOS code; the bus returns the last prefetched word.
    pub last_bios_fetch: u32,
    /// True when CPU is executing outside BIOS region; in that state, BIOS
    /// reads should return last_bios_fetch instead of actual BIOS contents.
    pub outside_bios: bool,

    pub write_count_by_region: [u64; 16],
}

impl Bus {
    pub fn new(rom: Vec<u8>) -> Self {
        Bus {
            bios: BIOS.to_vec(),
            ewram: Box::new([0u8; 256 * 1024]),
            iwram: Box::new([0u8; 32 * 1024]),
            rom,
            sram: Box::new([0xFFu8; 64 * 1024]),
            ppu: Box::new(Ppu::new()),
            apu: Apu::new(),
            dma: DmaController::new(),
            timers: Timers::new(),
            keypad: Keypad::new(),
            ie: 0,
            if_: 0,
            ime: false,
            halted: false,
            stopped: false,
            postflg: 0,
            waitcnt: 0,
            internal_memory_control: 0,
            open_bus: 0,
            cycle_remainder: 0,
            cycles: 0,
            prefetch_active: false,
            last_bios_fetch: 0xE129F000,
            outside_bios: false,
            write_count_by_region: [0; 16],
        }
    }

    pub fn reset(&mut self) {
        for b in self.ewram.iter_mut() { *b = 0; }
        for b in self.iwram.iter_mut() { *b = 0; }
        self.ppu.reset();
        self.apu.reset();
        self.dma.reset();
        self.timers.reset();
        self.keypad.reset();
        self.ie = 0;
        self.if_ = 0;
        self.ime = false;
        self.halted = false;
        self.stopped = false;
        self.postflg = 0;
        self.waitcnt = 0;
        self.internal_memory_control = 0;
        self.open_bus = 0;
        self.cycle_remainder = 0;
        self.cycles = 0;
    }

    pub fn raise_irq(&mut self, mask: u16) {
        self.if_ |= mask;
        if self.ie & mask != 0 {
            self.halted = false;
        }
    }

    pub fn check_keypad_irq(&mut self) {
        if self.keypad.irq_pending() {
            self.raise_irq(IRQ_KEYPAD);
        }
    }

    /// Tick all timing-driven hardware by `cycles` system cycles.
    pub fn tick(&mut self, cycles: u32) {
        self.cycles = self.cycles.wrapping_add(cycles as u64);

        // Timers
        let timer_irqs = self.timers.step(cycles);
        if timer_irqs != 0 {
            self.if_ |= timer_irqs;
            if self.ie & timer_irqs != 0 {
                self.halted = false;
            }
        }
        // FIFO updates on timer overflow for DSound — independent of IRQ enable
        for ch in 0..4u8 {
            let n = self.timers.t[ch as usize].overflow_count;
            for _ in 0..n {
                self.apu.on_timer_overflow(ch, &mut self.dma);
            }
        }

        // PPU
        let ppu_events = self.ppu.step(cycles);
        if ppu_events.irqs != 0 {
            self.if_ |= ppu_events.irqs;
            if self.ie & ppu_events.irqs != 0 {
                self.halted = false;
            }
        }
        for _ in 0..ppu_events.vblank_count {
            self.dma.on_vblank();
        }
        for _ in 0..ppu_events.hblank_count {
            self.dma.on_hblank();
        }

        // APU sample generation
        self.apu.step(cycles);
    }

    /// Run any pending DMAs, returns true if any DMA was active and consumed cycles.
    pub fn run_dma(&mut self) -> bool {
        let mut ran = false;
        loop {
            let any = crate::dma::dma_step(self);
            if !any { break; }
            ran = true;
        }
        ran
    }
}

impl Bus {
    // -------------- Memory access --------------

    fn region(addr: u32) -> u8 {
        ((addr >> 24) & 0x0F) as u8
    }

    pub fn read8(&mut self, addr: u32) -> u8 {
        let r = self.read32(addr & !3);
        let shift = (addr & 3) * 8;
        (r >> shift) as u8
    }

    pub fn read16(&mut self, addr: u32) -> u16 {
        let a = addr & !1;
        let r = self.read32(a & !3);
        let shift = (a & 2) * 8;
        (r >> shift) as u16
    }

    pub fn read32(&mut self, addr: u32) -> u32 {
        let a = addr & !3;
        let v = self.read32_inner(a);
        self.open_bus = v;
        // Track region 5 reads
        if Self::region(a) == 5 {
            self.write_count_by_region[8] = self.write_count_by_region[8].wrapping_add(1);
        }
        v
    }

    fn read32_inner(&mut self, addr: u32) -> u32 {
        let region = Self::region(addr);
        match region {
            0x0 | 0x1 => {
                if (addr as usize) < self.bios.len() {
                    if self.outside_bios {
                        self.last_bios_fetch
                    } else {
                        let v = u32::from_le_bytes(self.bios[addr as usize..addr as usize + 4].try_into().unwrap());
                        self.last_bios_fetch = v;
                        v
                    }
                } else {
                    self.open_bus
                }
            }
            0x2 => {
                let off = (addr as usize) & 0x3FFFC;
                u32::from_le_bytes(self.ewram[off..off + 4].try_into().unwrap())
            }
            0x3 => {
                let off = (addr as usize) & 0x7FFC;
                u32::from_le_bytes(self.iwram[off..off + 4].try_into().unwrap())
            }
            0x4 => self.read_io32(addr),
            0x5 => {
                let off = (addr as usize) & 0x3FC;
                u32::from_le_bytes(self.ppu.palette[off..off + 4].try_into().unwrap())
            }
            0x6 => {
                let mut off = (addr as usize) & 0x1FFFC;
                if off >= 0x18000 { off -= 0x8000; }
                u32::from_le_bytes(self.ppu.vram[off..off + 4].try_into().unwrap())
            }
            0x7 => {
                let off = (addr as usize) & 0x3FC;
                u32::from_le_bytes(self.ppu.oam[off..off + 4].try_into().unwrap())
            }
            0x8..=0xD => {
                let off = (addr as usize) & 0x01FFFFFC;
                if off + 4 <= self.rom.len() {
                    u32::from_le_bytes(self.rom[off..off + 4].try_into().unwrap())
                } else {
                    let half = (off >> 1) & 0xFFFF;
                    let v = (half | ((half + 1) << 16)) as u32;
                    v
                }
            }
            0xE | 0xF => {
                let b = self.sram[(addr as usize) & 0xFFFF];
                let b = b as u32;
                b | (b << 8) | (b << 16) | (b << 24)
            }
            _ => self.open_bus,
        }
    }

    pub fn write8(&mut self, addr: u32, val: u8) {
        let region = Self::region(addr);
        match region {
            0x2 => {
                let off = (addr as usize) & 0x3FFFF;
                self.ewram[off] = val;
            }
            0x3 => {
                let off = (addr as usize) & 0x7FFF;
                self.iwram[off] = val;
            }
            0x4 => self.write_io8(addr, val),
            0x5 => {
                let v = (val as u16) | ((val as u16) << 8);
                self.write16(addr & !1, v);
            }
            0x6 => {
                let mut off = (addr as usize) & 0x1FFFE;
                if off >= 0x18000 { off -= 0x8000; }
                let bg_end = if self.ppu.dispcnt & 0x7 >= 3 { 0x14000 } else { 0x10000 };
                if off < bg_end {
                    let v = (val as u16) | ((val as u16) << 8);
                    self.ppu.vram[off] = (v & 0xFF) as u8;
                    self.ppu.vram[off + 1] = (v >> 8) as u8;
                }
            }
            0x7 => {
                // OAM: byte writes ignored
            }
            0xE | 0xF => {
                self.sram[(addr as usize) & 0xFFFF] = val;
            }
            _ => {}
        }
    }

    pub fn write16(&mut self, addr: u32, val: u16) {
        let a = addr & !1;
        let region = Self::region(a);
        match region {
            0x2 => {
                let off = (a as usize) & 0x3FFFE;
                self.ewram[off] = (val & 0xFF) as u8;
                self.ewram[off + 1] = (val >> 8) as u8;
            }
            0x3 => {
                let off = (a as usize) & 0x7FFE;
                self.iwram[off] = (val & 0xFF) as u8;
                self.iwram[off + 1] = (val >> 8) as u8;
            }
            0x4 => self.write_io16(a, val),
            0x5 => {
                let off = (a as usize) & 0x3FE;
                self.ppu.palette[off] = (val & 0xFF) as u8;
                self.ppu.palette[off + 1] = (val >> 8) as u8;
            }
            0x6 => {
                let mut off = (a as usize) & 0x1FFFE;
                if off >= 0x18000 { off -= 0x8000; }
                self.ppu.vram[off] = (val & 0xFF) as u8;
                self.ppu.vram[off + 1] = (val >> 8) as u8;
            }
            0x7 => {
                let off = (a as usize) & 0x3FE;
                self.ppu.oam[off] = (val & 0xFF) as u8;
                self.ppu.oam[off + 1] = (val >> 8) as u8;
            }
            0xE | 0xF => {
                let v = (val >> ((a & 1) * 8)) as u8;
                self.sram[(a as usize) & 0xFFFF] = v;
            }
            _ => {}
        }
    }

    pub fn write32(&mut self, addr: u32, val: u32) {
        let a = addr & !3;
        let region = Self::region(a);
        self.write_count_by_region[region as usize] += 1;
        match region {
            0x2 => {
                let off = (a as usize) & 0x3FFFC;
                self.ewram[off..off + 4].copy_from_slice(&val.to_le_bytes());
            }
            0x3 => {
                let off = (a as usize) & 0x7FFC;
                self.iwram[off..off + 4].copy_from_slice(&val.to_le_bytes());
            }
            0x4 => self.write_io32(a, val),
            0x5 => {
                let off = (a as usize) & 0x3FC;
                self.ppu.palette[off..off + 4].copy_from_slice(&val.to_le_bytes());
            }
            0x6 => {
                let mut off = (a as usize) & 0x1FFFC;
                if off >= 0x18000 { off -= 0x8000; }
                self.ppu.vram[off..off + 4].copy_from_slice(&val.to_le_bytes());
            }
            0x7 => {
                let off = (a as usize) & 0x3FC;
                self.ppu.oam[off..off + 4].copy_from_slice(&val.to_le_bytes());
            }
            0xE | 0xF => {
                self.write8(a, val as u8);
            }
            _ => {}
        }
    }

    // -------- IO --------

    pub fn read_io8(&mut self, addr: u32) -> u8 {
        let v = self.read_io16(addr & !1);
        (v >> ((addr & 1) * 8)) as u8
    }

    pub fn read_io16(&mut self, addr: u32) -> u16 {
        let a = addr & 0xFFFFFE;
        let local = a & 0x00FF_FFFE;
        // Internal Memory Control at 0x04000800-0x04000803.
        if local == 0x800 {
            return self.internal_memory_control as u16;
        }
        if local == 0x802 {
            return (self.internal_memory_control >> 16) as u16;
        }
        if local >= 0x400 {
            return self.open_bus as u16;
        }
        let off = (a & 0x3FE) as usize;
        match a & 0x3FF {
            0x000 => self.ppu.dispcnt,
            0x002 => self.ppu.green_swap,
            0x004 => self.ppu.dispstat,
            0x006 => self.ppu.vcount,
            0x008..=0x00F => self.ppu.read_bgcnt(off),
            0x048 => self.ppu.winin,
            0x04A => self.ppu.winout,
            0x050 => self.ppu.bldcnt,
            0x052 => self.ppu.bldalpha,
            0x054 => self.ppu.bldy,

            // Sound
            0x060..=0x0AE => self.apu.read16(0x0400_0000 | (a as u32 & 0x3FF)),

            // DMA
            0x0B0..=0x0DF => self.dma.read16(0x0400_0000 | (a as u32 & 0x3FF)),

            // Timers
            0x100..=0x10F => self.timers.read16(0x0400_0000 | (a as u32 & 0x3FF)),

            // Keypad
            0x130 => self.keypad.keyinput(),
            0x132 => self.keypad.cnt,

            0x200 => self.ie,
            0x202 => self.if_,
            0x204 => self.waitcnt,
            0x208 => self.ime as u16,
            0x20A => 0,
            0x300 => self.postflg as u16,

            _ => self.open_bus as u16,
        }
    }

    pub fn read_io32(&mut self, addr: u32) -> u32 {
        let lo = self.read_io16(addr & !3) as u32;
        let hi = self.read_io16((addr & !3) + 2) as u32;
        lo | (hi << 16)
    }

    pub fn write_io8(&mut self, addr: u32, val: u8) {
        let a = addr & !1;
        match addr & 0xFFFFFF {
            0x000301 => {
                // HALTCNT: bit 7 = Stop (low-power), 0 = Halt. Both put the
                // CPU in halted state; Stop additionally restricts the wake
                // sources but our halt-clear logic (any IE-matched IRQ) is a
                // close-enough approximation.
                self.halted = true;
                if val & 0x80 != 0 {
                    self.stopped = true;
                }
                return;
            }
            0x000300 => {
                self.postflg = val | (self.postflg & 0xFE);
                return;
            }
            _ => {}
        }
        // IF (0x4000202-0x4000203) is write-1-to-clear. An 8-bit write must only
        // affect the targeted byte of IF; combining with the current value via
        // read/modify/write would spuriously acknowledge bits in the other byte.
        if (addr & 0xFFFFFE) == 0x000202 {
            let mask = if (addr & 1) == 0 { val as u16 } else { (val as u16) << 8 };
            self.if_ &= !mask;
            return;
        }
        let cur = self.read_io16(a);
        let new = if (addr & 1) == 0 {
            (cur & 0xFF00) | val as u16
        } else {
            (cur & 0x00FF) | ((val as u16) << 8)
        };
        self.write_io16(a, new);
    }

    pub fn write_io16(&mut self, addr: u32, val: u16) {
        let a = addr & 0xFFFFFE;
        let local = a & 0x00FF_FFFE; // strip region high bits
        // Internal Memory Control at 0x04000800-0x04000803 is outside the
        // 0x3FF dispatch window — handle it separately so it doesn't fold
        // onto DISPCNT (0x000).
        if local == 0x800 || local == 0x802 {
            self.internal_memory_control = if local == 0x800 {
                (self.internal_memory_control & 0xFFFF_0000) | val as u32
            } else {
                (self.internal_memory_control & 0x0000_FFFF) | ((val as u32) << 16)
            };
            return;
        }
        // Outside the 0x4000000-0x40003FF IO window, ignore the write.
        if local >= 0x400 {
            return;
        }
        match a & 0x3FF {
            0x000 => self.ppu.write_dispcnt(val),
            0x002 => self.ppu.green_swap = val,
            0x004 => self.ppu.write_dispstat(val),
            0x006 => {} // VCOUNT read-only
            0x008..=0x05F => self.ppu.write_io16(a as u32, val),

            0x060..=0x0AE => self.apu.write16(0x0400_0000 | (a as u32 & 0x3FF), val),

            0x0B0..=0x0DF => self.dma.write16(0x0400_0000 | (a as u32 & 0x3FF), val),

            0x100..=0x10F => self.timers.write16(0x0400_0000 | (a as u32 & 0x3FF), val),

            0x130 => {} // KEYINPUT read-only
            0x132 => {
                self.keypad.cnt = val & 0xC3FF;
                // Re-evaluate keypad IRQ on KEYCNT change
                if self.keypad.irq_pending() {
                    self.if_ |= IRQ_KEYPAD;
                    if self.ie & IRQ_KEYPAD != 0 {
                        self.halted = false;
                    }
                }
            }

            0x200 => {
                self.ie = val & 0x3FFF;
                // Newly enabled bits may match pending IF — wake from halt.
                if self.ie & self.if_ != 0 {
                    self.halted = false;
                }
            }
            0x202 => self.if_ &= !val,
            0x204 => self.waitcnt = val & 0x7FFF,
            0x208 => self.ime = (val & 1) != 0,
            0x20A => {}

            // POSTFLG (0x300) + HALTCNT (0x301): 16-bit write should drive both
            // byte registers; otherwise STRH-style writes silently no-op.
            0x300 => {
                self.write_io8(0x4000300, val as u8);
                self.write_io8(0x4000301, (val >> 8) as u8);
            }

            _ => {}
        }
    }

    pub fn write_io32(&mut self, addr: u32, val: u32) {
        let a = addr & !3;
        self.write_io16(a, val as u16);
        self.write_io16(a + 2, (val >> 16) as u16);
    }

    // -------- Read with cycles (for cpu fetches & data accesses) --------

    pub fn cycles_for_access(&self, addr: u32, width: AccessWidth, _seq: bool) -> u32 {
        // Simplified: 1-cycle for everything except ROM/EWRAM. Good enough to start.
        let region = Self::region(addr);
        match region {
            0x2 => match width { AccessWidth::Word => 6, _ => 3 },
            0x5 | 0x7 => 1,
            0x6 => match width { AccessWidth::Word => 2, _ => 1 },
            0x8..=0xD => match width { AccessWidth::Word => 8, _ => 5 },
            _ => 1,
        }
    }
}

#[derive(Copy, Clone)]
pub enum AccessWidth {
    Byte,
    Half,
    Word,
}
