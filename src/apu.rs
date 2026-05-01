use crate::dma::DmaController;

const SAMPLE_RATE: u32 = 32768;
const CYCLES_PER_SAMPLE: u32 = 16 * 1024 * 1024 / SAMPLE_RATE; // 512

pub struct Apu {
    pub samples: Vec<i16>,

    // SOUNDCNT_L (0x080)
    pub soundcnt_l: u16,
    // SOUNDCNT_H (0x082)
    pub soundcnt_h: u16,
    // SOUNDCNT_X (0x084)
    pub soundcnt_x: u16,
    // SOUNDBIAS (0x088)
    pub soundbias: u16,

    // FIFO A/B
    pub fifo_a: VecDeque,
    pub fifo_b: VecDeque,
    pub fifo_a_sample: i8,
    pub fifo_b_sample: i8,

    pub sample_counter: u32,
}

pub struct VecDeque {
    data: [i8; 32],
    head: u8,
    tail: u8,
    len: u8,
}

impl VecDeque {
    fn new() -> Self {
        VecDeque { data: [0; 32], head: 0, tail: 0, len: 0 }
    }
    fn clear(&mut self) {
        self.head = 0; self.tail = 0; self.len = 0;
    }
    fn push(&mut self, v: i8) {
        if self.len < 32 {
            self.data[self.tail as usize] = v;
            self.tail = (self.tail + 1) & 31;
            self.len += 1;
        }
    }
    fn pop(&mut self) -> Option<i8> {
        if self.len == 0 { return None; }
        let v = self.data[self.head as usize];
        self.head = (self.head + 1) & 31;
        self.len -= 1;
        Some(v)
    }
    fn len(&self) -> u8 { self.len }
}

impl Apu {
    pub fn new() -> Self {
        Apu {
            samples: Vec::with_capacity(2 * 1024),
            soundcnt_l: 0,
            soundcnt_h: 0,
            soundcnt_x: 0,
            soundbias: 0x200,
            fifo_a: VecDeque::new(),
            fifo_b: VecDeque::new(),
            fifo_a_sample: 0,
            fifo_b_sample: 0,
            sample_counter: 0,
        }
    }

    pub fn reset(&mut self) {
        self.samples.clear();
        self.soundcnt_l = 0;
        self.soundcnt_h = 0;
        self.soundcnt_x = 0;
        self.soundbias = 0x200;
        self.fifo_a.clear();
        self.fifo_b.clear();
        self.fifo_a_sample = 0;
        self.fifo_b_sample = 0;
        self.sample_counter = 0;
    }

    pub fn drain_into(&mut self, out: &mut Vec<i16>) {
        out.extend_from_slice(&self.samples);
        self.samples.clear();
    }

    pub fn step(&mut self, cycles: u32) {
        self.sample_counter += cycles;
        while self.sample_counter >= CYCLES_PER_SAMPLE {
            self.sample_counter -= CYCLES_PER_SAMPLE;
            self.emit_sample();
        }
    }

    fn emit_sample(&mut self) {
        // Channel A volume: bit 2 of soundcnt_h
        let vol_a = if self.soundcnt_h & 0x0004 != 0 { 1 } else { 2 }; // 100% or 50%
        let vol_b = if self.soundcnt_h & 0x0008 != 0 { 1 } else { 2 };
        let a = (self.fifo_a_sample as i32) * 2 / vol_a;
        let b = (self.fifo_b_sample as i32) * 2 / vol_b;
        let mut l = 0i32;
        let mut r = 0i32;
        if self.soundcnt_h & 0x0200 != 0 { r += a; }
        if self.soundcnt_h & 0x0100 != 0 { l += a; }
        if self.soundcnt_h & 0x2000 != 0 { r += b; }
        if self.soundcnt_h & 0x1000 != 0 { l += b; }
        // Scale to i16
        let l16 = (l * 64).clamp(-32768, 32767) as i16;
        let r16 = (r * 64).clamp(-32768, 32767) as i16;
        self.samples.push(l16);
        self.samples.push(r16);
    }

    pub fn on_timer_overflow(&mut self, timer: u8, dma: &mut DmaController) {
        // Channel A timer = bit 10 of soundcnt_h. 0=Timer0, 1=Timer1.
        let timer_a = (self.soundcnt_h >> 10) & 1;
        let timer_b = (self.soundcnt_h >> 14) & 1;
        if timer == timer_a as u8 {
            if let Some(s) = self.fifo_a.pop() { self.fifo_a_sample = s; }
            if self.fifo_a.len() <= 16 {
                dma.request_fifo_a();
            }
        }
        if timer == timer_b as u8 {
            if let Some(s) = self.fifo_b.pop() { self.fifo_b_sample = s; }
            if self.fifo_b.len() <= 16 {
                dma.request_fifo_b();
            }
        }
    }

    pub fn read16(&self, addr: u32) -> u16 {
        match addr & 0xFFF {
            0x080 => self.soundcnt_l,
            0x082 => self.soundcnt_h,
            0x084 => self.soundcnt_x,
            0x088 => self.soundbias,
            _ => 0,
        }
    }

    pub fn write16(&mut self, addr: u32, val: u16) {
        match addr & 0xFFF {
            0x080 => self.soundcnt_l = val & 0xFF77,
            0x082 => {
                self.soundcnt_h = val;
                if val & 0x0800 != 0 { self.fifo_a.clear(); self.fifo_a_sample = 0; }
                if val & 0x8000 != 0 { self.fifo_b.clear(); self.fifo_b_sample = 0; }
            }
            0x084 => self.soundcnt_x = (self.soundcnt_x & 0x000F) | (val & 0x0080),
            0x088 => self.soundbias = val,
            0x0A0 | 0x0A1 | 0x0A2 | 0x0A3 => {
                // FIFO A
                self.fifo_a.push((val & 0xFF) as i8);
                self.fifo_a.push(((val >> 8) & 0xFF) as i8);
            }
            0x0A4 | 0x0A5 | 0x0A6 | 0x0A7 => {
                self.fifo_b.push((val & 0xFF) as i8);
                self.fifo_b.push(((val >> 8) & 0xFF) as i8);
            }
            _ => {}
        }
    }
}
