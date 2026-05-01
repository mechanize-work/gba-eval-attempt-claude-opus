use crate::bus::Bus;

#[derive(Clone, Copy, Default)]
pub struct DmaChannel {
    pub sad: u32,
    pub dad: u32,
    pub cnt_l: u16,
    pub cnt_h: u16,

    pub src: u32,
    pub dst: u32,
    pub count: u32,
    pub active: bool,
    pub repeat_pending: bool,
}

pub struct DmaController {
    pub ch: [DmaChannel; 4],
    pub fifo_a_pending: bool,
    pub fifo_b_pending: bool,
    pub running: bool,
}

impl DmaController {
    pub fn new() -> Self {
        DmaController {
            ch: [DmaChannel::default(); 4],
            fifo_a_pending: false,
            fifo_b_pending: false,
            running: false,
        }
    }

    pub fn reset(&mut self) {
        self.ch = [DmaChannel::default(); 4];
        self.fifo_a_pending = false;
        self.fifo_b_pending = false;
        self.running = false;
    }

    pub fn read16(&self, addr: u32) -> u16 {
        let ch = ((addr - 0x0400_00B0) / 12) as usize;
        if ch >= 4 { return 0; }
        let off = (addr - 0x0400_00B0) - (ch as u32) * 12;
        let c = &self.ch[ch];
        match off {
            0x8 => 0, // CNT_L (write-only)
            0xA => c.cnt_h,
            _ => 0,
        }
    }

    pub fn write16(&mut self, addr: u32, val: u16) {
        let ch_idx = ((addr - 0x0400_00B0) / 12) as usize;
        if ch_idx >= 4 { return; }
        let off = (addr - 0x0400_00B0) - (ch_idx as u32) * 12;
        let c = &mut self.ch[ch_idx];
        match off {
            0x0 => c.sad = (c.sad & 0xFFFF_0000) | val as u32,
            0x2 => c.sad = (c.sad & 0x0000_FFFF) | ((val as u32) << 16),
            0x4 => c.dad = (c.dad & 0xFFFF_0000) | val as u32,
            0x6 => c.dad = (c.dad & 0x0000_FFFF) | ((val as u32) << 16),
            0x8 => c.cnt_l = val,
            0xA => {
                let was_enabled = c.cnt_h & 0x8000 != 0;
                c.cnt_h = val;
                let now_enabled = val & 0x8000 != 0;
                if !was_enabled && now_enabled {
                    c.src = c.sad & if ch_idx == 0 { 0x07FF_FFFF } else { 0x0FFF_FFFF };
                    c.dst = c.dad & if ch_idx == 3 { 0x0FFF_FFFF } else { 0x07FF_FFFF };
                    c.count = if c.cnt_l == 0 {
                        if ch_idx == 3 { 0x10000 } else { 0x4000 }
                    } else {
                        c.cnt_l as u32 & if ch_idx == 3 { 0xFFFF } else { 0x3FFF }
                    };
                    let timing = (val >> 12) & 3;
                    if timing == 0 {
                        c.active = true;
                    } else {
                        c.active = false;
                    }
                } else if !now_enabled {
                    c.active = false;
                }
            }
            _ => {}
        }
    }

    pub fn on_vblank(&mut self) {
        for ch in 0..4 {
            if self.ch[ch].cnt_h & 0x8000 != 0 && (self.ch[ch].cnt_h >> 12) & 3 == 1 {
                self.ch[ch].active = true;
                let cnt_l = self.ch[ch].cnt_l;
                let max = if ch == 3 { 0x10000 } else { 0x4000 };
                self.ch[ch].count = if cnt_l == 0 { max } else {
                    cnt_l as u32 & if ch == 3 { 0xFFFF } else { 0x3FFF }
                };
            }
        }
    }

    pub fn on_hblank(&mut self) {
        for ch in 0..4 {
            if self.ch[ch].cnt_h & 0x8000 != 0 && (self.ch[ch].cnt_h >> 12) & 3 == 2 {
                self.ch[ch].active = true;
                let cnt_l = self.ch[ch].cnt_l;
                let max = if ch == 3 { 0x10000 } else { 0x4000 };
                self.ch[ch].count = if cnt_l == 0 { max } else {
                    cnt_l as u32 & if ch == 3 { 0xFFFF } else { 0x3FFF }
                };
            }
        }
    }

    pub fn request_fifo_a(&mut self) {
        self.fifo_a_pending = true;
        // Find DMA1 or DMA2 with timing=3 and dest=0x040000A0
        for ch in [1, 2] {
            let c = &mut self.ch[ch];
            if c.cnt_h & 0x8000 != 0 && (c.cnt_h >> 12) & 3 == 3
                && (c.dad & 0x07FF_FFFF) == 0x040000A0
            {
                c.active = true;
                c.count = 4; // FIFO transfers 4 words
                break;
            }
        }
    }
    pub fn request_fifo_b(&mut self) {
        self.fifo_b_pending = true;
        for ch in [1, 2] {
            let c = &mut self.ch[ch];
            if c.cnt_h & 0x8000 != 0 && (c.cnt_h >> 12) & 3 == 3
                && (c.dad & 0x07FF_FFFF) == 0x040000A4
            {
                c.active = true;
                c.count = 4;
                break;
            }
        }
    }
}

/// Free-function step — runs at most one DMA channel transfer round.
/// Returns true if a DMA actually ran. Stops when no active channels remain.
pub fn dma_step(_bus: &mut Bus) -> bool {
        // Find highest priority active channel
        let mut chosen = None;
        for i in 0..4 {
            if _bus.dma.ch[i].active {
                chosen = Some(i);
                break;
            }
        }
        let ch = match chosen { Some(c) => c, None => return false };
        let c = _bus.dma.ch[ch];
        let timing = (c.cnt_h >> 12) & 3;
        // FIFO DMA forces 32-bit transfers and fixed-destination, regardless of cnt_h bits.
        let is_fifo = timing == 3 && (ch == 1 || ch == 2);
        let word = if is_fifo { true } else { c.cnt_h & 0x0400 != 0 };
        let dst_inc = if is_fifo {
            0i32
        } else {
            match (c.cnt_h >> 5) & 3 {
                0 => if word { 4i32 } else { 2 },
                1 => -(if word { 4 } else { 2 }),
                2 => 0,
                _ => if word { 4 } else { 2 }, // increment+reload
            }
        };
        let src_inc = match (c.cnt_h >> 7) & 3 {
            0 => if word { 4i32 } else { 2 },
            1 => -(if word { 4 } else { 2 }),
            2 => 0,
            _ => if word { 4 } else { 2 },
        };
        let mut src = c.src;
        let mut dst = c.dst;
        let mut count = c.count;
        // 2-cycle DMA startup latency before transfers begin.
        _bus.tick(2);
        while count > 0 {
            if word {
                let v = _bus.read32(src);
                _bus.write32(dst, v);
                _bus.tick(2);
            } else {
                let v = _bus.read16(src) as u32;
                _bus.write16(dst, v as u16);
                _bus.tick(2);
            }
            src = (src as i64 + src_inc as i64) as u32;
            dst = (dst as i64 + dst_inc as i64) as u32;
            count -= 1;
        }
        let cnt_h = c.cnt_h;
        let repeat = cnt_h & 0x0200 != 0;
        let irq = cnt_h & 0x4000 != 0;

        // Update channel
        let cref = &mut _bus.dma.ch[ch];
        cref.src = src;
        if (cnt_h >> 5) & 3 != 3 {
            cref.dst = dst;
        }
        cref.active = false;
        // FIFO DMA (timing=3) implicitly repeats — hardware ignores the repeat bit.
        // For other modes, only clear enable when repeat is not set.
        if !is_fifo && (!repeat || timing == 0) {
            cref.cnt_h &= !0x8000;
        }
        if irq {
            let m = match ch {
                0 => crate::bus::IRQ_DMA0,
                1 => crate::bus::IRQ_DMA1,
                2 => crate::bus::IRQ_DMA2,
                _ => crate::bus::IRQ_DMA3,
            };
            _bus.if_ |= m;
            if _bus.ie & m != 0 { _bus.halted = false; }
        }
        true
}
