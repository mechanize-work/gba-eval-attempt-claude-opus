use crate::dma::DmaController;

const SAMPLE_RATE: u32 = 32768;
// 16777216 Hz / 32768 Hz = 512 cycles per sample
const CYCLES_PER_SAMPLE: u32 = 16777216 / SAMPLE_RATE;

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
    pub fifo_a: ApuFifo,
    pub fifo_b: ApuFifo,
    pub fifo_a_sample: i8,
    pub fifo_b_sample: i8,

    pub sample_counter: u32,

    // PSG channels
    pub ch1: SquareChannel,
    pub ch2: SquareChannel,
    pub ch3: WaveChannel,
    pub ch4: NoiseChannel,

    pub frame_seq: FrameSequencer,
}

pub struct FrameSequencer {
    pub counter: u32,  // counts in cycles
    pub step: u8,      // 0..7, advances every 1/512 sec = 32768 cycles
}

impl FrameSequencer {
    pub fn new() -> Self { FrameSequencer { counter: 0, step: 0 } }
    pub fn reset(&mut self) { self.counter = 0; self.step = 0; }
}

#[derive(Default)]
pub struct SquareChannel {
    pub enabled: bool,
    pub duty: u8,        // 0..3
    pub length_load: u8, // 0..63
    pub length_counter: u32,
    pub length_enable: bool,
    pub envelope_step: u8,
    pub envelope_dir: u8,
    pub envelope_init: u8,
    pub volume: u8,
    pub envelope_counter: u32,
    pub freq: u16,       // 11-bit
    pub freq_counter: i32,
    pub duty_step: u8,   // 0..7

    // Sweep (only ch1)
    pub sweep_period: u8,
    pub sweep_neg: bool,
    pub sweep_shift: u8,
    pub sweep_counter: u32,
    pub sweep_enabled: bool,
    pub sweep_freq_shadow: u16,
}

#[derive(Default)]
pub struct WaveChannel {
    pub enabled: bool,
    pub dac_on: bool,
    pub bank_mode_64: bool,
    pub bank: u8,
    pub length_load: u8,
    pub length_counter: u32,
    pub length_enable: bool,
    pub volume: u8,    // 0=mute, 1=100%, 2=50%, 3=25%, 4-7=75%(force_75)
    pub force_75: bool,
    pub freq: u16,
    pub freq_counter: i32,
    pub pos: u8,       // 0..63
    pub samples: [u8; 32],  // 32 bytes, 64 4-bit samples
}

#[derive(Default)]
pub struct NoiseChannel {
    pub enabled: bool,
    pub length_load: u8,
    pub length_counter: u32,
    pub length_enable: bool,
    pub envelope_step: u8,
    pub envelope_dir: u8,
    pub envelope_init: u8,
    pub volume: u8,
    pub envelope_counter: u32,
    pub clock_shift: u8,
    pub width_mode: u8,
    pub divisor_code: u8,
    pub freq_counter: i32,
    pub lfsr: u16,
}

const DUTY_PATTERNS: [u8; 4] = [0b00000001, 0b10000001, 0b10000111, 0b01111110];

pub struct ApuFifo {
    data: [i8; 32],
    head: u8,
    tail: u8,
    len: u8,
}

impl ApuFifo {
    fn new() -> Self {
        ApuFifo { data: [0; 32], head: 0, tail: 0, len: 0 }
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
            fifo_a: ApuFifo::new(),
            fifo_b: ApuFifo::new(),
            fifo_a_sample: 0,
            fifo_b_sample: 0,
            sample_counter: 0,
            ch1: SquareChannel::default(),
            ch2: SquareChannel::default(),
            ch3: WaveChannel::default(),
            ch4: NoiseChannel::default(),
            frame_seq: FrameSequencer::new(),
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
        self.ch1 = SquareChannel::default();
        self.ch2 = SquareChannel::default();
        self.ch3 = WaveChannel::default();
        self.ch4 = NoiseChannel::default();
        self.ch4.lfsr = 0x7FFF;
        self.frame_seq.reset();
    }

    pub fn drain_into(&mut self, out: &mut Vec<i16>) {
        out.extend_from_slice(&self.samples);
        self.samples.clear();
    }

    pub fn step(&mut self, cycles: u32) {
        // Step PSG channels
        for _ in 0..cycles {
            self.tick_one();
        }
        // Sample generation
        self.sample_counter += cycles;
        while self.sample_counter >= CYCLES_PER_SAMPLE {
            self.sample_counter -= CYCLES_PER_SAMPLE;
            self.emit_sample();
        }
    }

    fn tick_one(&mut self) {
        // Frame sequencer at 512Hz = 16777216 / 512 = 32768 cycles per step
        self.frame_seq.counter += 1;
        if self.frame_seq.counter >= 32768 {
            self.frame_seq.counter -= 32768;
            let step = self.frame_seq.step;
            self.frame_seq.step = (step + 1) & 7;
            // Length: steps 0,2,4,6
            if step % 2 == 0 {
                if self.ch1.length_enable && self.ch1.length_counter > 0 {
                    self.ch1.length_counter -= 1;
                    if self.ch1.length_counter == 0 { self.ch1.enabled = false; }
                }
                if self.ch2.length_enable && self.ch2.length_counter > 0 {
                    self.ch2.length_counter -= 1;
                    if self.ch2.length_counter == 0 { self.ch2.enabled = false; }
                }
                if self.ch3.length_enable && self.ch3.length_counter > 0 {
                    self.ch3.length_counter -= 1;
                    if self.ch3.length_counter == 0 { self.ch3.enabled = false; }
                }
                if self.ch4.length_enable && self.ch4.length_counter > 0 {
                    self.ch4.length_counter -= 1;
                    if self.ch4.length_counter == 0 { self.ch4.enabled = false; }
                }
            }
            // Sweep: steps 2, 6
            if step == 2 || step == 6 {
                self.tick_sweep();
            }
            // Envelope: step 7
            if step == 7 {
                self.tick_envelope_square(true);
                self.tick_envelope_square(false);
                self.tick_envelope_noise();
            }
        }
        // Frequency timers (16777216 Hz base)
        self.tick_ch1_freq();
        self.tick_ch2_freq();
        self.tick_ch3_freq();
        self.tick_ch4_freq();
    }

    fn tick_ch1_freq(&mut self) {
        if !self.ch1.enabled { return; }
        self.ch1.freq_counter -= 1;
        if self.ch1.freq_counter <= 0 {
            self.ch1.freq_counter = (2048 - self.ch1.freq as i32) * 4;
            self.ch1.duty_step = (self.ch1.duty_step + 1) & 7;
        }
    }

    fn tick_ch2_freq(&mut self) {
        if !self.ch2.enabled { return; }
        self.ch2.freq_counter -= 1;
        if self.ch2.freq_counter <= 0 {
            self.ch2.freq_counter = (2048 - self.ch2.freq as i32) * 4;
            self.ch2.duty_step = (self.ch2.duty_step + 1) & 7;
        }
    }

    fn tick_ch3_freq(&mut self) {
        if !self.ch3.enabled || !self.ch3.dac_on { return; }
        self.ch3.freq_counter -= 1;
        if self.ch3.freq_counter <= 0 {
            self.ch3.freq_counter = (2048 - self.ch3.freq as i32) * 2;
            self.ch3.pos = (self.ch3.pos + 1) & if self.ch3.bank_mode_64 { 63 } else { 31 };
        }
    }

    fn tick_ch4_freq(&mut self) {
        if !self.ch4.enabled { return; }
        self.ch4.freq_counter -= 1;
        if self.ch4.freq_counter <= 0 {
            let div: i32 = match self.ch4.divisor_code {
                0 => 8, 1 => 16, 2 => 32, 3 => 48, 4 => 64, 5 => 80, 6 => 96, _ => 112,
            };
            self.ch4.freq_counter = div << self.ch4.clock_shift;
            // Tick LFSR
            let bit = (self.ch4.lfsr ^ (self.ch4.lfsr >> 1)) & 1;
            self.ch4.lfsr >>= 1;
            self.ch4.lfsr |= bit << 14;
            if self.ch4.width_mode != 0 {
                self.ch4.lfsr = (self.ch4.lfsr & !0x40) | (bit << 6);
            }
        }
    }

    fn tick_sweep(&mut self) {
        if !self.ch1.sweep_enabled { return; }
        if self.ch1.sweep_counter > 0 {
            self.ch1.sweep_counter -= 1;
        }
        if self.ch1.sweep_counter == 0 {
            self.ch1.sweep_counter = if self.ch1.sweep_period == 0 { 8 } else { self.ch1.sweep_period as u32 };
            if self.ch1.sweep_period != 0 && self.ch1.sweep_shift != 0 {
                let new_freq = self.ch1_sweep_calc();
                if new_freq <= 2047 {
                    self.ch1.freq = new_freq as u16;
                    self.ch1.sweep_freq_shadow = new_freq as u16;
                } else {
                    self.ch1.enabled = false;
                }
            }
        }
    }

    fn ch1_sweep_calc(&self) -> u32 {
        let shadow = self.ch1.sweep_freq_shadow as u32;
        let delta = shadow >> self.ch1.sweep_shift;
        if self.ch1.sweep_neg {
            shadow.saturating_sub(delta)
        } else {
            shadow + delta
        }
    }

    fn tick_envelope_square(&mut self, ch1: bool) {
        let ch = if ch1 { &mut self.ch1 } else { &mut self.ch2 };
        if ch.envelope_step == 0 { return; }
        ch.envelope_counter += 1;
        if ch.envelope_counter >= ch.envelope_step as u32 {
            ch.envelope_counter = 0;
            if ch.envelope_dir != 0 {
                if ch.volume < 15 { ch.volume += 1; }
            } else {
                if ch.volume > 0 { ch.volume -= 1; }
            }
        }
    }

    fn tick_envelope_noise(&mut self) {
        let ch = &mut self.ch4;
        if ch.envelope_step == 0 { return; }
        ch.envelope_counter += 1;
        if ch.envelope_counter >= ch.envelope_step as u32 {
            ch.envelope_counter = 0;
            if ch.envelope_dir != 0 {
                if ch.volume < 15 { ch.volume += 1; }
            } else {
                if ch.volume > 0 { ch.volume -= 1; }
            }
        }
    }

    fn ch1_output(&self) -> i32 {
        if !self.ch1.enabled { return 0; }
        let pat = DUTY_PATTERNS[self.ch1.duty as usize];
        if (pat >> (7 - self.ch1.duty_step)) & 1 != 0 {
            self.ch1.volume as i32
        } else { -(self.ch1.volume as i32) }
    }
    fn ch2_output(&self) -> i32 {
        if !self.ch2.enabled { return 0; }
        let pat = DUTY_PATTERNS[self.ch2.duty as usize];
        if (pat >> (7 - self.ch2.duty_step)) & 1 != 0 {
            self.ch2.volume as i32
        } else { -(self.ch2.volume as i32) }
    }
    fn ch3_output(&self) -> i32 {
        if !self.ch3.enabled || !self.ch3.dac_on { return 0; }
        let idx = self.ch3.pos as usize;
        let bank_off = if self.ch3.bank_mode_64 { 0 } else { (self.ch3.bank as usize) * 16 };
        let byte = self.ch3.samples[bank_off + idx / 2];
        let nib = if idx & 1 != 0 { byte & 0xF } else { byte >> 4 };
        let s = nib as i32 - 8; // signed
        let v = match self.ch3.volume {
            1 => s,
            2 => s / 2,
            3 => s / 4,
            _ => 0,
        };
        if self.ch3.force_75 { (s * 3) / 4 } else { v }
    }
    fn ch4_output(&self) -> i32 {
        if !self.ch4.enabled { return 0; }
        if self.ch4.lfsr & 1 == 0 {
            self.ch4.volume as i32
        } else { -(self.ch4.volume as i32) }
    }

    fn emit_sample(&mut self) {
        // Master sound enable
        let master_on = self.soundcnt_x & 0x80 != 0;
        if !master_on {
            self.samples.push(0);
            self.samples.push(0);
            return;
        }
        // SOUNDCNT_L: bits 0-2 = right vol, 4-6 = left vol,
        //             bits 8-11 = right en, 12-15 = left en
        let psg_r_vol = (self.soundcnt_l & 7) as i32 + 1;
        let psg_l_vol = ((self.soundcnt_l >> 4) & 7) as i32 + 1;
        let psg_r_en = (self.soundcnt_l >> 8) & 0xF;
        let psg_l_en = (self.soundcnt_l >> 12) & 0xF;

        let mut psg_l = 0i32;
        let mut psg_r = 0i32;
        let outs = [self.ch1_output(), self.ch2_output(), self.ch3_output(), self.ch4_output()];
        for i in 0..4 {
            let bit = 1 << i;
            if psg_l_en & bit != 0 { psg_l += outs[i]; }
            if psg_r_en & bit != 0 { psg_r += outs[i]; }
        }
        psg_l *= psg_l_vol;
        psg_r *= psg_r_vol;

        // Master PSG volume from soundcnt_h bits 0-1 (00=25%, 01=50%, 10=100%, 11 reserved)
        let psg_vol_div = match self.soundcnt_h & 3 { 0 => 4, 1 => 2, 2 => 1, _ => 1 };
        psg_l /= psg_vol_div;
        psg_r /= psg_vol_div;

        let vol_a = if self.soundcnt_h & 0x0004 != 0 { 1 } else { 2 };
        let vol_b = if self.soundcnt_h & 0x0008 != 0 { 1 } else { 2 };
        let a = (self.fifo_a_sample as i32) * 2 / vol_a;
        let b = (self.fifo_b_sample as i32) * 2 / vol_b;

        let mut l = psg_l;
        let mut r = psg_r;
        // SOUNDCNT_H bits: 8=A_R, 9=A_L, 12=B_R, 13=B_L
        if self.soundcnt_h & 0x0100 != 0 { r += a * 4; }
        if self.soundcnt_h & 0x0200 != 0 { l += a * 4; }
        if self.soundcnt_h & 0x1000 != 0 { r += b * 4; }
        if self.soundcnt_h & 0x2000 != 0 { l += b * 4; }

        // SOUNDBIAS adds offset (default 0x200)
        let bias = (self.soundbias & 0x3FF) as i32;
        let scale = 16; // arbitrary final scale to i16
        let l16 = ((l + bias - 0x200) * scale).clamp(-32768, 32767) as i16;
        let r16 = ((r + bias - 0x200) * scale).clamp(-32768, 32767) as i16;
        self.samples.push(l16);
        self.samples.push(r16);
    }

    pub fn on_timer_overflow(&mut self, timer: u8, dma: &mut DmaController) {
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
        // Readable channel state per GBATEK. Length-counter loads (low bits of
        // SOUND[1234]CNT_L/H) are write-only; freq/trigger fields likewise.
        // Other config bits read back as last written.
        match addr & 0xFFF {
            // SOUND1CNT_L (sweep): shift bits 0-2, direction bit 3, period bits 4-6.
            0x060 => {
                (self.ch1.sweep_shift as u16)
                    | ((self.ch1.sweep_neg as u16) << 3)
                    | ((self.ch1.sweep_period as u16) << 4)
            }
            // SOUND1CNT_H (duty/envelope): duty bits 6-7, envelope bits 8-15.
            0x062 => {
                ((self.ch1.duty as u16) << 6)
                    | ((self.ch1.envelope_step as u16) << 8)
                    | ((self.ch1.envelope_dir as u16) << 11)
                    | ((self.ch1.envelope_init as u16) << 12)
            }
            // SOUND2CNT_L (duty/envelope) — same layout as SOUND1CNT_H.
            0x068 => {
                ((self.ch2.duty as u16) << 6)
                    | ((self.ch2.envelope_step as u16) << 8)
                    | ((self.ch2.envelope_dir as u16) << 11)
                    | ((self.ch2.envelope_init as u16) << 12)
            }
            // SOUND3CNT_L (DAC/bank): bit 5 bank_mode_64, bit 6 bank, bit 7 dac_on.
            0x070 => {
                ((self.ch3.bank_mode_64 as u16) << 5)
                    | ((self.ch3.bank as u16) << 6)
                    | ((self.ch3.dac_on as u16) << 7)
            }
            // SOUND3CNT_H (volume): bits 13-14 volume, bit 15 force_75.
            0x072 => {
                ((self.ch3.volume as u16) << 13)
                    | ((self.ch3.force_75 as u16) << 15)
            }
            // SOUND4CNT_L (envelope): bits 8-15 envelope.
            0x078 => {
                ((self.ch4.envelope_step as u16) << 8)
                    | ((self.ch4.envelope_dir as u16) << 11)
                    | ((self.ch4.envelope_init as u16) << 12)
            }
            // SOUND4CNT_H (noise freq): bits 0-2 divisor, bit 3 width, bits 4-7 shift.
            0x07C => {
                (self.ch4.divisor_code as u16)
                    | ((self.ch4.width_mode as u16) << 3)
                    | ((self.ch4.clock_shift as u16) << 4)
            }
            0x080 => self.soundcnt_l,
            0x082 => self.soundcnt_h,
            0x084 => {
                // SOUNDCNT_X: bits 0-3 active flags, bit 7 master enable, others reserved
                let mut x = self.soundcnt_x & 0x0080;
                if self.ch1.enabled { x |= 0x01; }
                if self.ch2.enabled { x |= 0x02; }
                if self.ch3.enabled { x |= 0x04; }
                if self.ch4.enabled { x |= 0x08; }
                x
            }
            0x088 => self.soundbias,
            // Wave RAM reads — per GBATEK, the I/O window (0x90..0x9F) maps
            // to the bank NOT currently being played by the channel (matching
            // the write path). 16 bytes addressable as 8 halfwords.
            0x090..=0x09F => {
                let off = (addr & 0xF) as usize;
                let bank = ((!self.ch3.bank) & 1) as usize * 16;
                u16::from_le_bytes([
                    self.ch3.samples[bank + off],
                    self.ch3.samples[bank + off + 1],
                ])
            }
            _ => 0,
        }
    }

    pub fn write16(&mut self, addr: u32, val: u16) {
        let off = addr & 0xFFF;
        // When master is off, only writes to SOUNDCNT_X (0x084) and SOUNDBIAS (0x088)
        // are accepted. Other writes are ignored.
        let master_on = self.soundcnt_x & 0x80 != 0;
        if !master_on && off != 0x084 && off != 0x088 {
            // Allow FIFO writes too — games may pre-load FIFO before enabling sound
            if !(off >= 0x0A0 && off <= 0x0A7) {
                return;
            }
        }
        match off {
            0x060 => self.write_ch1_lo(val),
            0x062 => self.write_ch1_hi(val),
            0x064 => self.write_ch1_freq(val),
            0x068 => self.write_ch2_lo(val),
            0x06C => self.write_ch2_freq(val),
            0x070 => self.write_ch3_dac(val),
            0x072 => self.write_ch3_lo(val),
            0x074 => self.write_ch3_freq(val),
            0x078 => self.write_ch4_lo(val),
            0x07C => self.write_ch4_freq(val),
            0x080 => self.soundcnt_l = val & 0xFF77,
            0x082 => {
                // SOUNDCNT_H: bits 0-3 are PSG ratio + DMA volume; bits 8-10, 12-14
                // are DMA enable/timer; bits 11, 15 are FIFO reset (write-only,
                // auto-clear); bits 4-7 are reserved (always read 0).
                self.soundcnt_h = val & 0x770F;
                if val & 0x0800 != 0 { self.fifo_a.clear(); self.fifo_a_sample = 0; }
                if val & 0x8000 != 0 { self.fifo_b.clear(); self.fifo_b_sample = 0; }
            }
            0x084 => {
                let was_on = self.soundcnt_x & 0x80 != 0;
                let now_on = val & 0x80 != 0;
                // Channel enable flags (bits 0-3) are read-only — computed
                // dynamically on read; only bit 7 (master enable) is writable.
                self.soundcnt_x = val & 0x0080;
                if was_on && !now_on {
                    // Master disabled — reset channel state and clear PSG/DMA
                    // sound mixers (SOUNDCNT_L/H), matching real hardware which
                    // zeros these on master-off.
                    self.ch1.enabled = false;
                    self.ch2.enabled = false;
                    self.ch3.enabled = false;
                    self.ch4.enabled = false;
                    self.fifo_a.clear();
                    self.fifo_b.clear();
                    self.fifo_a_sample = 0;
                    self.fifo_b_sample = 0;
                    self.soundcnt_l = 0;
                    self.soundcnt_h = 0;
                }
            }
            0x088 => self.soundbias = val & 0xC3FF, // bits 10-13 reserved
            0x090..=0x09F => {
                let off = (addr & 0xF) as usize;
                let bank = ((!self.ch3.bank) & 1) as usize * 16;
                self.ch3.samples[bank + off] = val as u8;
                self.ch3.samples[bank + off + 1] = (val >> 8) as u8;
            }
            0x0A0 | 0x0A2 => {
                self.fifo_a.push((val & 0xFF) as i8);
                self.fifo_a.push(((val >> 8) & 0xFF) as i8);
            }
            0x0A4 | 0x0A6 => {
                self.fifo_b.push((val & 0xFF) as i8);
                self.fifo_b.push(((val >> 8) & 0xFF) as i8);
            }
            _ => {}
        }
    }

    fn write_ch1_lo(&mut self, val: u16) {
        // SOUND1CNT_L (0x60): sweep
        self.ch1.sweep_period = ((val >> 4) & 7) as u8;
        self.ch1.sweep_neg = val & 0x08 != 0;
        self.ch1.sweep_shift = (val & 7) as u8;
    }
    fn write_ch1_hi(&mut self, val: u16) {
        // SOUND1CNT_H (0x62): duty/length/envelope
        self.ch1.length_load = (val & 0x3F) as u8;
        self.ch1.length_counter = 64 - self.ch1.length_load as u32;
        self.ch1.duty = ((val >> 6) & 3) as u8;
        self.ch1.envelope_step = ((val >> 8) & 7) as u8;
        self.ch1.envelope_dir = ((val >> 11) & 1) as u8;
        self.ch1.envelope_init = ((val >> 12) & 0xF) as u8;
    }
    fn write_ch1_freq(&mut self, val: u16) {
        // SOUND1CNT_X (0x64): freq+trigger
        self.ch1.freq = val & 0x7FF;
        self.ch1.length_enable = val & 0x4000 != 0;
        if val & 0x8000 != 0 {
            self.ch1.enabled = true;
            self.ch1.volume = self.ch1.envelope_init;
            self.ch1.envelope_counter = 0;
            self.ch1.freq_counter = (2048 - self.ch1.freq as i32) * 4;
            if self.ch1.length_counter == 0 { self.ch1.length_counter = 64; }
            self.ch1.sweep_freq_shadow = self.ch1.freq;
            self.ch1.sweep_counter = if self.ch1.sweep_period == 0 { 8 } else { self.ch1.sweep_period as u32 };
            self.ch1.sweep_enabled = self.ch1.sweep_period != 0 || self.ch1.sweep_shift != 0;
            // Per spec: on trigger, if sweep shift > 0, perform an overflow
            // check immediately. If the calculated frequency exceeds 2047,
            // the channel is disabled at trigger time.
            if self.ch1.sweep_shift != 0 {
                let new_freq = self.ch1_sweep_calc();
                if new_freq > 2047 {
                    self.ch1.enabled = false;
                }
            }
        }
    }
    fn write_ch2_lo(&mut self, val: u16) {
        self.ch2.length_load = (val & 0x3F) as u8;
        self.ch2.length_counter = 64 - self.ch2.length_load as u32;
        self.ch2.duty = ((val >> 6) & 3) as u8;
        self.ch2.envelope_step = ((val >> 8) & 7) as u8;
        self.ch2.envelope_dir = ((val >> 11) & 1) as u8;
        self.ch2.envelope_init = ((val >> 12) & 0xF) as u8;
    }
    fn write_ch2_freq(&mut self, val: u16) {
        self.ch2.freq = val & 0x7FF;
        self.ch2.length_enable = val & 0x4000 != 0;
        if val & 0x8000 != 0 {
            self.ch2.enabled = true;
            self.ch2.volume = self.ch2.envelope_init;
            self.ch2.envelope_counter = 0;
            self.ch2.freq_counter = (2048 - self.ch2.freq as i32) * 4;
            if self.ch2.length_counter == 0 { self.ch2.length_counter = 64; }
        }
    }
    fn write_ch3_dac(&mut self, val: u16) {
        self.ch3.bank_mode_64 = val & 0x20 != 0;
        self.ch3.bank = ((val >> 6) & 1) as u8;
        self.ch3.dac_on = val & 0x80 != 0;
        if !self.ch3.dac_on { self.ch3.enabled = false; }
    }
    fn write_ch3_lo(&mut self, val: u16) {
        self.ch3.length_load = (val & 0xFF) as u8;
        self.ch3.length_counter = 256 - self.ch3.length_load as u32;
        self.ch3.volume = ((val >> 13) & 3) as u8;
        self.ch3.force_75 = val & 0x8000 != 0;
    }
    fn write_ch3_freq(&mut self, val: u16) {
        self.ch3.freq = val & 0x7FF;
        self.ch3.length_enable = val & 0x4000 != 0;
        if val & 0x8000 != 0 && self.ch3.dac_on {
            self.ch3.enabled = true;
            self.ch3.pos = 0;
            self.ch3.freq_counter = (2048 - self.ch3.freq as i32) * 2;
            if self.ch3.length_counter == 0 { self.ch3.length_counter = 256; }
        }
    }
    fn write_ch4_lo(&mut self, val: u16) {
        self.ch4.length_load = (val & 0x3F) as u8;
        self.ch4.length_counter = 64 - self.ch4.length_load as u32;
        self.ch4.envelope_step = ((val >> 8) & 7) as u8;
        self.ch4.envelope_dir = ((val >> 11) & 1) as u8;
        self.ch4.envelope_init = ((val >> 12) & 0xF) as u8;
    }
    fn write_ch4_freq(&mut self, val: u16) {
        self.ch4.divisor_code = (val & 7) as u8;
        self.ch4.width_mode = ((val >> 3) & 1) as u8;
        self.ch4.clock_shift = ((val >> 4) & 0xF) as u8;
        self.ch4.length_enable = val & 0x4000 != 0;
        if val & 0x8000 != 0 {
            self.ch4.enabled = true;
            self.ch4.volume = self.ch4.envelope_init;
            self.ch4.envelope_counter = 0;
            self.ch4.lfsr = 0x7FFF;
            let div: i32 = match self.ch4.divisor_code {
                0 => 8, 1 => 16, 2 => 32, 3 => 48, 4 => 64, 5 => 80, 6 => 96, _ => 112,
            };
            self.ch4.freq_counter = div << self.ch4.clock_shift;
            if self.ch4.length_counter == 0 { self.ch4.length_counter = 64; }
        }
    }
}
