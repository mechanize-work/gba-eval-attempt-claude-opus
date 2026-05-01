use crate::bus::{IRQ_TIMER0, IRQ_TIMER1, IRQ_TIMER2, IRQ_TIMER3};

#[derive(Clone, Copy, Default)]
pub struct Timer {
    pub counter: u16,
    pub reload: u16,
    pub control: u16,
    pub prescaler_count: u32,
    pub overflowed: bool,
    pub overflow_count: u32,
    pub enabled: bool,
}

pub struct Timers {
    pub t: [Timer; 4],
}

impl Timers {
    pub fn new() -> Self { Timers { t: [Timer::default(); 4] } }

    pub fn reset(&mut self) {
        self.t = [Timer::default(); 4];
    }

    pub fn read16(&self, addr: u32) -> u16 {
        let idx = ((addr - 0x4000_0100) / 4) as usize;
        if idx >= 4 { return 0; }
        let off = (addr - 0x4000_0100) - (idx as u32) * 4;
        match off {
            0 => self.t[idx].counter,
            2 => self.t[idx].control,
            _ => 0,
        }
    }

    pub fn write16(&mut self, addr: u32, val: u16) {
        let idx = ((addr - 0x4000_0100) / 4) as usize;
        if idx >= 4 { return; }
        let off = (addr - 0x4000_0100) - (idx as u32) * 4;
        match off {
            0 => self.t[idx].reload = val,
            2 => {
                let was_enabled = self.t[idx].enabled;
                self.t[idx].control = val & 0xC7;
                let now_enabled = val & 0x80 != 0;
                if !was_enabled && now_enabled {
                    self.t[idx].counter = self.t[idx].reload;
                    self.t[idx].prescaler_count = 0;
                }
                self.t[idx].enabled = now_enabled;
            }
            _ => {}
        }
    }

    fn prescaler(ctrl: u16) -> u32 {
        match ctrl & 3 {
            0 => 1,
            1 => 64,
            2 => 256,
            _ => 1024,
        }
    }

    pub fn step(&mut self, cycles: u32) -> u16 {
        let mut irqs = 0u16;
        for t in self.t.iter_mut() { t.overflowed = false; t.overflow_count = 0; }
        let mut prev_overflow_count = 0u32;
        for i in 0..4 {
            if !self.t[i].enabled {
                prev_overflow_count = 0;
                continue;
            }
            let cascade = i > 0 && (self.t[i].control & 0x04) != 0;
            let increments = if cascade {
                prev_overflow_count
            } else {
                let p = Self::prescaler(self.t[i].control);
                let total = self.t[i].prescaler_count + cycles;
                let inc = total / p;
                self.t[i].prescaler_count = total % p;
                inc
            };
            let mut counter = self.t[i].counter as u32;
            let mut overflow_count = 0u32;
            counter += increments;
            while counter >= 0x10000 {
                counter -= 0x10000 - self.t[i].reload as u32;
                overflow_count += 1;
            }
            self.t[i].counter = counter as u16;
            self.t[i].overflow_count = overflow_count;
            if overflow_count > 0 {
                self.t[i].overflowed = true;
                if self.t[i].control & 0x40 != 0 {
                    irqs |= match i {
                        0 => IRQ_TIMER0,
                        1 => IRQ_TIMER1,
                        2 => IRQ_TIMER2,
                        _ => IRQ_TIMER3,
                    };
                }
                prev_overflow_count = overflow_count;
            } else {
                prev_overflow_count = 0;
            }
        }
        irqs
    }

    pub fn overflowed(&self, ch: u8) -> bool {
        self.t[ch as usize].overflowed
    }
}
