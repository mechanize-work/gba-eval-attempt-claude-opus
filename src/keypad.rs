// GBA keypad — KEYINPUT (0x4000130) is *active-low* in hardware, but our ABI
// presents keys as active-high. We translate here.
//
// Bits: 0=A, 1=B, 2=Select, 3=Start, 4=Right, 5=Left, 6=Up, 7=Down, 8=R, 9=L

pub struct Keypad {
    /// Active-high mask of held keys (matches our ABI).
    pub held: u16,
    /// KEYCNT register
    pub cnt: u16,
}

impl Keypad {
    pub fn new() -> Self {
        Keypad { held: 0, cnt: 0 }
    }

    pub fn reset(&mut self) {
        self.held = 0;
        self.cnt = 0;
    }

    pub fn set_keys(&mut self, k: u32) {
        self.held = (k & 0x3FF) as u16;
    }

    /// Read KEYINPUT (active-low representation).
    pub fn keyinput(&self) -> u16 {
        (!self.held) & 0x3FF
    }

    /// Returns true if KEYCNT condition is currently met (for IRQ).
    pub fn irq_pending(&self) -> bool {
        if self.cnt & 0x4000 == 0 {
            return false;
        }
        let mask = self.cnt & 0x3FF;
        let pressed = self.held;
        if self.cnt & 0x8000 != 0 {
            // AND mode: all selected keys must be held
            (pressed & mask) == mask && mask != 0
        } else {
            // OR mode: any selected key
            (pressed & mask) != 0
        }
    }
}
