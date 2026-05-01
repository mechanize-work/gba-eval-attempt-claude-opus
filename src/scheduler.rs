// Simple scheduler placeholder — we run the emulator with cycle-stepping
// rather than an explicit event scheduler for now. Future work could add
// a heap-based event queue for ppu hblank, timer overflow, dma etc.

#[allow(dead_code)]
#[derive(Default)]
pub struct Scheduler;
