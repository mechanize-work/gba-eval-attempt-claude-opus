use crate::bus::{IRQ_HBLANK, IRQ_VBLANK, IRQ_VCOUNT};

pub const SCREEN_W: usize = 240;
pub const SCREEN_H: usize = 160;
pub const FB_LEN: usize = SCREEN_W * SCREEN_H;

pub struct PpuEvents {
    pub irqs: u16,
    /// Count of HBlank-start events during this tick batch — multiple HBlanks
    /// can occur in a single long tick, and each must trigger HBlank-DMA.
    pub hblank_count: u32,
    /// Count of VBlank-start events during this tick batch.
    pub vblank_count: u32,
}

pub struct Ppu {
    pub framebuffer: Vec<u32>, // SCREEN_W * SCREEN_H

    pub vram: Box<[u8; 96 * 1024]>,
    pub palette: Box<[u8; 1024]>,
    pub oam: Box<[u8; 1024]>,

    pub dispcnt: u16,
    pub green_swap: u16,
    pub dispstat: u16,
    pub vcount: u16,
    pub bgcnt: [u16; 4],
    pub bghofs: [u16; 4],
    pub bgvofs: [u16; 4],

    pub bg2pa: i16,
    pub bg2pb: i16,
    pub bg2pc: i16,
    pub bg2pd: i16,
    pub bg2x: i32,
    pub bg2y: i32,

    pub bg3pa: i16,
    pub bg3pb: i16,
    pub bg3pc: i16,
    pub bg3pd: i16,
    pub bg3x: i32,
    pub bg3y: i32,

    pub bg2x_internal: i32,
    pub bg2y_internal: i32,
    pub bg3x_internal: i32,
    pub bg3y_internal: i32,

    pub winh: [u16; 2],
    pub winv: [u16; 2],
    pub winin: u16,
    pub winout: u16,
    pub mosaic: u16,
    pub bldcnt: u16,
    pub bldalpha: u16,
    pub bldy: u16,

    pub dot: u32,
    pub frame_counter: u32,

    // Per-line scratch buffers (avoid per-pixel allocations in hot path)
    pub line_bg: [[Pixel; SCREEN_W]; 4],
    pub line_obj: [Pixel; SCREEN_W],
    pub line_obj_window: [bool; SCREEN_W],
}

#[derive(Copy, Clone, Default)]
pub struct Pixel {
    pub color: u16,    // RGB555
    pub priority: u8,  // 0..3 (BGs and OBJs share this)
    pub valid: bool,
    pub semi_transparent: bool, // for OBJ alpha
}

impl Ppu {
    pub fn new() -> Self {
        Ppu {
            framebuffer: vec![0xFF000000u32; FB_LEN],
            vram: Box::new([0u8; 96 * 1024]),
            palette: Box::new([0u8; 1024]),
            oam: Box::new([0u8; 1024]),
            dispcnt: 0x0080,
            green_swap: 0,
            dispstat: 0,
            vcount: 0,
            bgcnt: [0; 4],
            bghofs: [0; 4],
            bgvofs: [0; 4],
            bg2pa: 0x0100, bg2pb: 0, bg2pc: 0, bg2pd: 0x0100,
            bg2x: 0, bg2y: 0,
            bg3pa: 0x0100, bg3pb: 0, bg3pc: 0, bg3pd: 0x0100,
            bg3x: 0, bg3y: 0,
            bg2x_internal: 0, bg2y_internal: 0,
            bg3x_internal: 0, bg3y_internal: 0,
            winh: [0; 2],
            winv: [0; 2],
            winin: 0,
            winout: 0,
            mosaic: 0,
            bldcnt: 0,
            bldalpha: 0,
            bldy: 0,
            dot: 0,
            frame_counter: 0,
            line_bg: [[Pixel::default(); SCREEN_W]; 4],
            line_obj: [Pixel::default(); SCREEN_W],
            line_obj_window: [false; SCREEN_W],
        }
    }

    pub fn reset(&mut self) {
        for b in self.vram.iter_mut() { *b = 0; }
        for b in self.palette.iter_mut() { *b = 0; }
        for b in self.oam.iter_mut() { *b = 0; }
        for p in self.framebuffer.iter_mut() { *p = 0xFF000000; }
        self.dispcnt = 0x0080;
        self.dispstat = 0;
        self.vcount = 0;
        self.bgcnt = [0; 4];
        self.bghofs = [0; 4];
        self.bgvofs = [0; 4];
        self.bg2pa = 0x0100; self.bg2pb = 0; self.bg2pc = 0; self.bg2pd = 0x0100;
        self.bg3pa = 0x0100; self.bg3pb = 0; self.bg3pc = 0; self.bg3pd = 0x0100;
        self.bg2x = 0; self.bg2y = 0;
        self.bg3x = 0; self.bg3y = 0;
        self.bg2x_internal = 0; self.bg2y_internal = 0;
        self.bg3x_internal = 0; self.bg3y_internal = 0;
        self.winh = [0; 2];
        self.winv = [0; 2];
        self.winin = 0;
        self.winout = 0;
        self.mosaic = 0;
        self.bldcnt = 0;
        self.bldalpha = 0;
        self.bldy = 0;
        self.dot = 0;
        self.frame_counter = 0;
    }

    pub fn write_dispcnt(&mut self, v: u16) {
        self.dispcnt = v;
    }

    pub fn write_dispstat(&mut self, v: u16) {
        self.dispstat = (v & 0xFFF8) | (self.dispstat & 0x0007);
    }

    pub fn read_bgcnt(&self, off: usize) -> u16 {
        match off {
            0x008 => self.bgcnt[0],
            0x00A => self.bgcnt[1],
            0x00C => self.bgcnt[2],
            0x00E => self.bgcnt[3],
            _ => 0,
        }
    }

    pub fn write_io16(&mut self, addr: u32, val: u16) {
        match addr & 0xFF {
            0x08 => self.bgcnt[0] = val & 0xDFFF,
            0x0A => self.bgcnt[1] = val & 0xDFFF,
            0x0C => self.bgcnt[2] = val,
            0x0E => self.bgcnt[3] = val,
            0x10 => self.bghofs[0] = val & 0x1FF,
            0x12 => self.bgvofs[0] = val & 0x1FF,
            0x14 => self.bghofs[1] = val & 0x1FF,
            0x16 => self.bgvofs[1] = val & 0x1FF,
            0x18 => self.bghofs[2] = val & 0x1FF,
            0x1A => self.bgvofs[2] = val & 0x1FF,
            0x1C => self.bghofs[3] = val & 0x1FF,
            0x1E => self.bgvofs[3] = val & 0x1FF,

            0x20 => self.bg2pa = val as i16,
            0x22 => self.bg2pb = val as i16,
            0x24 => self.bg2pc = val as i16,
            0x26 => self.bg2pd = val as i16,
            0x28 => {
                self.bg2x = (self.bg2x & 0xFFFF_0000u32 as i32) | (val as u32 as i32);
                self.bg2x_internal = sign_extend_28(self.bg2x);
            }
            0x2A => {
                self.bg2x = ((val as u32) << 16) as i32 | (self.bg2x & 0xFFFF);
                self.bg2x_internal = sign_extend_28(self.bg2x);
            }
            0x2C => {
                self.bg2y = (self.bg2y & 0xFFFF_0000u32 as i32) | (val as u32 as i32);
                self.bg2y_internal = sign_extend_28(self.bg2y);
            }
            0x2E => {
                self.bg2y = ((val as u32) << 16) as i32 | (self.bg2y & 0xFFFF);
                self.bg2y_internal = sign_extend_28(self.bg2y);
            }
            0x30 => self.bg3pa = val as i16,
            0x32 => self.bg3pb = val as i16,
            0x34 => self.bg3pc = val as i16,
            0x36 => self.bg3pd = val as i16,
            0x38 => {
                self.bg3x = (self.bg3x & 0xFFFF_0000u32 as i32) | (val as u32 as i32);
                self.bg3x_internal = sign_extend_28(self.bg3x);
            }
            0x3A => {
                self.bg3x = ((val as u32) << 16) as i32 | (self.bg3x & 0xFFFF);
                self.bg3x_internal = sign_extend_28(self.bg3x);
            }
            0x3C => {
                self.bg3y = (self.bg3y & 0xFFFF_0000u32 as i32) | (val as u32 as i32);
                self.bg3y_internal = sign_extend_28(self.bg3y);
            }
            0x3E => {
                self.bg3y = ((val as u32) << 16) as i32 | (self.bg3y & 0xFFFF);
                self.bg3y_internal = sign_extend_28(self.bg3y);
            }
            0x40 => self.winh[0] = val,
            0x42 => self.winh[1] = val,
            0x44 => self.winv[0] = val,
            0x46 => self.winv[1] = val,
            0x48 => self.winin = val & 0x3F3F,
            0x4A => self.winout = val & 0x3F3F,
            0x4C => self.mosaic = val,
            0x50 => self.bldcnt = val & 0x3FFF,
            0x52 => self.bldalpha = val & 0x1F1F,
            0x54 => self.bldy = val & 0x1F,
            _ => {}
        }
    }

    pub fn step(&mut self, cycles: u32) -> PpuEvents {
        let mut evt = PpuEvents { irqs: 0, hblank_count: 0, vblank_count: 0 };
        let mut remaining = cycles;
        while remaining > 0 {
            // Determine the next event boundary: hblank start (dot=960), or end of line (dot=1232)
            let next_boundary = if self.dot < 960 { 960 } else { 1232 };
            let step = (next_boundary - self.dot).min(remaining);
            self.dot += step;
            remaining -= step;
            if self.dot == 960 {
                self.dispstat |= 0x02;
                if self.dispstat & 0x10 != 0 {
                    evt.irqs |= IRQ_HBLANK;
                }
                if self.vcount < 160 {
                    self.render_line(self.vcount as usize);
                    evt.hblank_count += 1;
                    self.bg2x_internal = self.bg2x_internal.wrapping_add(self.bg2pb as i32);
                    self.bg2y_internal = self.bg2y_internal.wrapping_add(self.bg2pd as i32);
                    self.bg3x_internal = self.bg3x_internal.wrapping_add(self.bg3pb as i32);
                    self.bg3y_internal = self.bg3y_internal.wrapping_add(self.bg3pd as i32);
                }
            }
            if self.dot >= 1232 {
                self.dot = 0;
                self.vcount += 1;
                if self.vcount >= 228 {
                    self.vcount = 0;
                    self.frame_counter = self.frame_counter.wrapping_add(1);
                    self.bg2x_internal = sign_extend_28(self.bg2x);
                    self.bg2y_internal = sign_extend_28(self.bg2y);
                    self.bg3x_internal = sign_extend_28(self.bg3x);
                    self.bg3y_internal = sign_extend_28(self.bg3y);
                }
                self.dispstat &= !0x02;
                let lyc = (self.dispstat >> 8) & 0xFF;
                if self.vcount == lyc {
                    self.dispstat |= 0x04;
                    if self.dispstat & 0x20 != 0 {
                        evt.irqs |= IRQ_VCOUNT;
                    }
                } else {
                    self.dispstat &= !0x04;
                }
                if self.vcount == 160 {
                    self.dispstat |= 0x01;
                    evt.vblank_count += 1;
                    if self.dispstat & 0x08 != 0 {
                        evt.irqs |= IRQ_VBLANK;
                    }
                } else if self.vcount == 227 {
                    self.dispstat &= !0x01;
                }
            }
        }
        evt
    }

    fn render_line(&mut self, y: usize) {
        if self.dispcnt & 0x80 != 0 {
            for x in 0..SCREEN_W {
                self.framebuffer[y * SCREEN_W + x] = 0xFFFFFFFF;
            }
            return;
        }
        // Reset scratch
        for bg in 0..4 { for x in 0..SCREEN_W { self.line_bg[bg][x] = Pixel::default(); } }
        for x in 0..SCREEN_W { self.line_obj[x] = Pixel::default(); self.line_obj_window[x] = false; }

        let mode = self.dispcnt & 0x7;
        match mode {
            0 => {
                for bg in 0..4 {
                    if self.dispcnt & (0x100 << bg) != 0 {
                        self.render_bg_text(bg, y);
                    }
                }
            }
            1 => {
                if self.dispcnt & 0x100 != 0 { self.render_bg_text(0, y); }
                if self.dispcnt & 0x200 != 0 { self.render_bg_text(1, y); }
                if self.dispcnt & 0x400 != 0 { self.render_bg_affine(2, y); }
            }
            2 => {
                if self.dispcnt & 0x400 != 0 { self.render_bg_affine(2, y); }
                if self.dispcnt & 0x800 != 0 { self.render_bg_affine(3, y); }
            }
            3 => self.render_mode3(y),
            4 => self.render_mode4(y),
            5 => self.render_mode5(y),
            _ => {}
        }
        if self.dispcnt & 0x1000 != 0 {
            self.render_objects(y);
        }
        self.compose_line(y);
    }

    fn render_bg_text(&mut self, bg: usize, y: usize) {
        let cnt = self.bgcnt[bg];
        let priority = (cnt & 3) as u8;
        let char_base = ((cnt >> 2) & 3) as usize * 0x4000;
        let mosaic = cnt & 0x40 != 0;
        let bpp8 = cnt & 0x80 != 0;
        let map_base = ((cnt >> 8) & 0x1F) as usize * 0x800;
        let size = (cnt >> 14) & 3;

        let (w_tiles, h_tiles) = match size { 0 => (32, 32), 1 => (64, 32), 2 => (32, 64), _ => (64, 64) };
        let scroll_x = self.bghofs[bg] as usize;
        let scroll_y = self.bgvofs[bg] as usize;

        let yp = if mosaic {
            let mh = ((self.mosaic >> 4) & 0xF) as usize + 1;
            (y / mh) * mh
        } else { y };
        let yy = (yp + scroll_y) & ((h_tiles * 8) - 1);

        for x in 0..SCREEN_W {
            let xp = if mosaic {
                let mw = (self.mosaic & 0xF) as usize + 1;
                (x / mw) * mw
            } else { x };
            let xx = (xp + scroll_x) & ((w_tiles * 8) - 1);

            // Find screen block: 32x32 tiles per block
            let mut block = 0usize;
            if w_tiles == 64 && xx >= 256 { block += 1; }
            if h_tiles == 64 && yy >= 256 { block += 2; }
            else if h_tiles == 32 && w_tiles == 64 && yy >= 256 { /* shouldn't happen */ }
            // For 32x64, second block is at yy >= 256
            if w_tiles == 32 && h_tiles == 64 && yy >= 256 { block = 1; }

            let tile_x = (xx & 0xFF) >> 3;
            let tile_y = (yy & 0xFF) >> 3;
            let map_off = map_base + block * 0x800 + (tile_y * 32 + tile_x) * 2;
            let entry = u16::from_le_bytes([self.vram[map_off], self.vram[map_off + 1]]);
            let tile_num = (entry & 0x3FF) as usize;
            let hflip = entry & 0x400 != 0;
            let vflip = entry & 0x800 != 0;
            let palette_num = ((entry >> 12) & 0xF) as usize;

            let mut tx = (xx & 7) as usize;
            let mut ty = (yy & 7) as usize;
            if hflip { tx = 7 - tx; }
            if vflip { ty = 7 - ty; }

            let pal_idx = if bpp8 {
                let off = char_base + tile_num * 64 + ty * 8 + tx;
                if off >= self.vram.len() { 0 } else { self.vram[off] as usize }
            } else {
                let off = char_base + tile_num * 32 + ty * 4 + (tx >> 1);
                if off >= self.vram.len() { 0 } else {
                    let b = self.vram[off];
                    let nib = if tx & 1 != 0 { b >> 4 } else { b & 0xF };
                    if nib == 0 { 0 } else { palette_num * 16 + nib as usize }
                }
            };
            if pal_idx == 0 {
                self.line_bg[bg][x] = Pixel::default();
            } else {
                let color = u16::from_le_bytes([self.palette[pal_idx * 2], self.palette[pal_idx * 2 + 1]]);
                self.line_bg[bg][x] = Pixel { color, priority, valid: true, semi_transparent: false };
            }
        }
    }

    fn render_bg_affine(&mut self, bg: usize, _y: usize) {
        let cnt = self.bgcnt[bg];
        let priority = (cnt & 3) as u8;
        let char_base = ((cnt >> 2) & 3) as usize * 0x4000;
        let mosaic = cnt & 0x40 != 0;
        let map_base = ((cnt >> 8) & 0x1F) as usize * 0x800;
        let size = (cnt >> 14) & 3;
        let map_size: i32 = match size { 0 => 16, 1 => 32, 2 => 64, _ => 128 };
        let map_pixels = map_size * 8;
        let wraparound = cnt & 0x2000 != 0;

        let (px, py, pa, pc) = if bg == 2 {
            (self.bg2x_internal, self.bg2y_internal, self.bg2pa as i32, self.bg2pc as i32)
        } else {
            (self.bg3x_internal, self.bg3y_internal, self.bg3pa as i32, self.bg3pc as i32)
        };
        let mw = if mosaic { ((self.mosaic & 0xF) as i32 + 1).max(1) } else { 1 };

        for x in 0..SCREEN_W {
            let xq = if mosaic { (x as i32 / mw) * mw } else { x as i32 };
            let cx = px + pa * xq;
            let cy = py + pc * xq;
            let mut sx = cx >> 8;
            let mut sy = cy >> 8;
            let in_bounds = if wraparound {
                sx = sx.rem_euclid(map_pixels);
                sy = sy.rem_euclid(map_pixels);
                true
            } else {
                sx >= 0 && sx < map_pixels && sy >= 0 && sy < map_pixels
            };
            if !in_bounds {
                self.line_bg[bg][x] = Pixel::default();
                continue;
            }
            let tile_x = (sx >> 3) as usize;
            let tile_y = (sy >> 3) as usize;
            let map_off = map_base + tile_y * map_size as usize + tile_x;
            if map_off >= self.vram.len() { continue; }
            let tile_num = self.vram[map_off] as usize;
            let off = char_base + tile_num * 64 + (sy as usize & 7) * 8 + (sx as usize & 7);
            let pal_idx = if off >= self.vram.len() { 0 } else { self.vram[off] as usize };
            if pal_idx == 0 {
                self.line_bg[bg][x] = Pixel::default();
            } else {
                let color = u16::from_le_bytes([self.palette[pal_idx * 2], self.palette[pal_idx * 2 + 1]]);
                self.line_bg[bg][x] = Pixel { color, priority, valid: true, semi_transparent: false };
            }
        }
    }

    fn render_mode3(&mut self, y: usize) {
        if self.dispcnt & 0x0400 == 0 { return; }
        let priority = (self.bgcnt[2] & 3) as u8;
        let mosaic = self.bgcnt[2] & 0x40 != 0;
        let mw = if mosaic { ((self.mosaic & 0xF) as i32 + 1).max(1) } else { 1 };
        let (px, py, pa, pc) = (self.bg2x_internal, self.bg2y_internal,
                                self.bg2pa as i32, self.bg2pc as i32);
        for x in 0..SCREEN_W {
            let xq = if mosaic { (x as i32 / mw) * mw } else { x as i32 };
            let cx = px + pa * xq;
            let cy = py + pc * xq;
            let sx = cx >> 8;
            let sy = cy >> 8;
            if sx < 0 || sx >= 240 || sy < 0 || sy >= 160 {
                self.line_bg[2][x] = Pixel::default();
                continue;
            }
            let off = (sy as usize * 240 + sx as usize) * 2;
            let pix = u16::from_le_bytes([self.vram[off], self.vram[off + 1]]);
            self.line_bg[2][x] = Pixel { color: pix, priority, valid: true, semi_transparent: false };
        }
        let _ = y;
    }

    fn render_mode4(&mut self, y: usize) {
        if self.dispcnt & 0x0400 == 0 { return; }
        let priority = (self.bgcnt[2] & 3) as u8;
        let mosaic = self.bgcnt[2] & 0x40 != 0;
        let mw = if mosaic { ((self.mosaic & 0xF) as i32 + 1).max(1) } else { 1 };
        let frame_base = if self.dispcnt & 0x0010 != 0 { 0xA000 } else { 0 };
        let (px, py, pa, pc) = (self.bg2x_internal, self.bg2y_internal,
                                self.bg2pa as i32, self.bg2pc as i32);
        for x in 0..SCREEN_W {
            let xq = if mosaic { (x as i32 / mw) * mw } else { x as i32 };
            let cx = px + pa * xq;
            let cy = py + pc * xq;
            let sx = cx >> 8;
            let sy = cy >> 8;
            if sx < 0 || sx >= 240 || sy < 0 || sy >= 160 {
                self.line_bg[2][x] = Pixel::default();
                continue;
            }
            let off = frame_base + sy as usize * 240 + sx as usize;
            let idx = self.vram[off] as usize;
            if idx == 0 { self.line_bg[2][x] = Pixel::default(); }
            else {
                let pix = u16::from_le_bytes([self.palette[idx * 2], self.palette[idx * 2 + 1]]);
                self.line_bg[2][x] = Pixel { color: pix, priority, valid: true, semi_transparent: false };
            }
        }
        let _ = y;
    }

    fn render_mode5(&mut self, y: usize) {
        if self.dispcnt & 0x0400 == 0 { return; }
        let priority = (self.bgcnt[2] & 3) as u8;
        let mosaic = self.bgcnt[2] & 0x40 != 0;
        let mw = if mosaic { ((self.mosaic & 0xF) as i32 + 1).max(1) } else { 1 };
        let frame_base = if self.dispcnt & 0x0010 != 0 { 0xA000 } else { 0 };
        let (px, py, pa, pc) = (self.bg2x_internal, self.bg2y_internal,
                                self.bg2pa as i32, self.bg2pc as i32);
        for x in 0..SCREEN_W {
            let xq = if mosaic { (x as i32 / mw) * mw } else { x as i32 };
            let cx = px + pa * xq;
            let cy = py + pc * xq;
            let sx = cx >> 8;
            let sy = cy >> 8;
            if sx < 0 || sx >= 160 || sy < 0 || sy >= 128 {
                self.line_bg[2][x] = Pixel::default();
                continue;
            }
            let off = frame_base + (sy as usize * 160 + sx as usize) * 2;
            let pix = u16::from_le_bytes([self.vram[off], self.vram[off + 1]]);
            self.line_bg[2][x] = Pixel { color: pix, priority, valid: true, semi_transparent: false };
        }
        let _ = y;
    }

    fn render_objects(&mut self, y: usize) {
        // Iterate OAM in priority order. Each OAM entry is 8 bytes (attr0/1/2 + filler).
        let one_dim = self.dispcnt & 0x0040 != 0;
        let bitmap_mode = (self.dispcnt & 0x7) >= 3;
        // Iterate forward: sprite 0 writes first; later sprites only overwrite
        // if they have strictly lower priority value (= higher visual priority).
        for n in 0..128 {
            let oam_off = n * 8;
            let attr0 = u16::from_le_bytes([self.oam[oam_off], self.oam[oam_off + 1]]);
            let attr1 = u16::from_le_bytes([self.oam[oam_off + 2], self.oam[oam_off + 3]]);
            let attr2 = u16::from_le_bytes([self.oam[oam_off + 4], self.oam[oam_off + 5]]);

            let obj_mode = (attr0 >> 10) & 3; // 0=normal, 1=blend, 2=window, 3=invalid
            if obj_mode == 3 { continue; }

            let affine = attr0 & 0x100 != 0;
            let disable = !affine && attr0 & 0x200 != 0;
            if disable { continue; }
            let double_size = affine && attr0 & 0x200 != 0;
            let y_pos = (attr0 & 0xFF) as i32;
            let mut shape = (attr0 >> 14) & 3;
            let size = (attr1 >> 14) & 3;
            let bpp8 = attr0 & 0x2000 != 0;

            // Sprite size lookup
            const SIZE_TABLE: [[(i32, i32); 4]; 3] = [
                [(8,8), (16,16), (32,32), (64,64)],   // square
                [(16,8), (32,8), (32,16), (64,32)],   // wide
                [(8,16), (8,32), (16,32), (32,64)],   // tall
            ];
            if shape == 3 { shape = 0; }
            let (w, h) = SIZE_TABLE[shape as usize][size as usize];
            let (bw, bh) = if double_size { (w * 2, h * 2) } else { (w, h) };

            let mut x_pos = (attr1 & 0x1FF) as i32;
            if x_pos & 0x100 != 0 { x_pos |= !0x1FF; }
            // Skip sprites entirely off-screen horizontally (left of 0 or
            // right of SCREEN_W) — saves the per-pixel loop overhead.
            if x_pos + bw <= 0 || x_pos >= SCREEN_W as i32 { continue; }

            // Y is treated as 8-bit unsigned wrapping at 256: a sprite at
            // y_pos covers screen rows (y_pos + 0)..(y_pos + bh - 1) modulo 256.
            // Replaces the older "shift by 256 if y_pos >= 160" rule, which
            // missed the wrap-around portion of large sprites placed at
            // y_pos < 160 with y_pos + bh > 256 (e.g. double-size affine).
            let line = y as i32;
            let sprite_iy_unwrapped = (line - y_pos).rem_euclid(256);
            if sprite_iy_unwrapped >= bh { continue; }
            let yy = line - sprite_iy_unwrapped;

            let priority = ((attr2 >> 10) & 3) as u8;
            let tile_num_base = (attr2 & 0x3FF) as usize;
            let palette_num = ((attr2 >> 12) & 0xF) as usize;
            let hflip = !affine && attr1 & 0x1000 != 0;
            let vflip = !affine && attr1 & 0x2000 != 0;
            let obj_mosaic = attr0 & 0x1000 != 0;
            let m_x = if obj_mosaic { ((self.mosaic >> 8) & 0xF) as i32 + 1 } else { 1 };
            let m_y = if obj_mosaic { ((self.mosaic >> 12) & 0xF) as i32 + 1 } else { 1 };

            // Affine matrix
            let (pa, pb, pc, pd) = if affine {
                let group = ((attr1 >> 9) & 0x1F) as usize;
                let pa = u16::from_le_bytes([self.oam[group * 32 + 6], self.oam[group * 32 + 7]]) as i16 as i32;
                let pb = u16::from_le_bytes([self.oam[group * 32 + 14], self.oam[group * 32 + 15]]) as i16 as i32;
                let pc = u16::from_le_bytes([self.oam[group * 32 + 22], self.oam[group * 32 + 23]]) as i16 as i32;
                let pd = u16::from_le_bytes([self.oam[group * 32 + 30], self.oam[group * 32 + 31]]) as i16 as i32;
                (pa, pb, pc, pd)
            } else {
                (0x100, 0, 0, 0x100)
            };
            let cx = bw / 2;
            let cy = bh / 2;
            let sprite_iy_raw = line - yy;
            // OBJ mosaic operates in sprite-local coordinates (matching the
            // X-axis mosaic), so each sprite has its own mosaic grid anchored
            // at its top-left.
            let sprite_iy = if obj_mosaic {
                (sprite_iy_raw / m_y) * m_y
            } else {
                sprite_iy_raw
            };

            for sx_raw in 0..bw {
                let sx = if obj_mosaic { (sx_raw / m_x) * m_x } else { sx_raw };
                let dx = (sx - cx) as i32;
                let dy = (sprite_iy - cy) as i32;
                let mut tex_x = (pa * dx + pb * dy) >> 8;
                let mut tex_y = (pc * dx + pd * dy) >> 8;
                tex_x += w / 2;
                tex_y += h / 2;
                if tex_x < 0 || tex_x >= w || tex_y < 0 || tex_y >= h { continue; }
                let mut tx = tex_x;
                let mut ty = tex_y;
                if hflip { tx = w - 1 - tx; }
                if vflip { ty = h - 1 - ty; }
                let tile_x = (tx >> 3) as usize;
                let tile_y = (ty >> 3) as usize;
                let in_tile_x = (tx & 7) as usize;
                let in_tile_y = (ty & 7) as usize;

                let tiles_per_row = if one_dim {
                    (w as usize) / 8
                } else {
                    if bpp8 { 16 } else { 32 }
                };
                let tile_step = if bpp8 { 2 } else { 1 };
                let tile_num = if one_dim {
                    tile_num_base + (tile_y * tiles_per_row + tile_x) * tile_step
                } else {
                    tile_num_base + tile_y * 32 + tile_x * tile_step
                };
                let tile_num = tile_num & 0x3FF;
                if bitmap_mode && tile_num < 0x200 { continue; } // First half of OBJ VRAM unavailable in bitmap modes
                let base = 0x10000 + tile_num * 32;
                let pal_idx = if bpp8 {
                    let off = base + in_tile_y * 8 + in_tile_x;
                    if off >= self.vram.len() { 0 } else { self.vram[off] as usize }
                } else {
                    let off = base + in_tile_y * 4 + (in_tile_x >> 1);
                    if off >= self.vram.len() { 0 } else {
                        let b = self.vram[off];
                        let nib = if in_tile_x & 1 != 0 { b >> 4 } else { b & 0xF };
                        if nib == 0 { 0 } else { palette_num * 16 + nib as usize }
                    }
                };
                if pal_idx == 0 { continue; }

                let screen_x = x_pos + sx_raw;
                if screen_x < 0 || screen_x >= SCREEN_W as i32 { continue; }

                if obj_mode == 2 {
                    // OBJ window
                    self.line_obj_window[screen_x as usize] = true;
                    continue;
                }
                let color_idx = pal_idx + 0x100;
                let color = u16::from_le_bytes([self.palette[color_idx * 2], self.palette[color_idx * 2 + 1]]);

                let cur = &self.line_obj[screen_x as usize];
                // Forward iteration: sprite 0 writes first, lower-numbered
                // sprite wins ties (strict-less overwrite preserves earliest).
                if !cur.valid || priority < cur.priority {
                    self.line_obj[screen_x as usize] = Pixel {
                        color,
                        priority,
                        valid: true,
                        semi_transparent: obj_mode == 1,
                    };
                }
            }
        }
    }

    fn compose_line(&mut self, y: usize) {
        let backdrop = u16::from_le_bytes([self.palette[0], self.palette[1]]);
        let win_enabled = self.dispcnt & 0xE000 != 0;
        let win0_on = self.dispcnt & 0x2000 != 0;
        let win1_on = self.dispcnt & 0x4000 != 0;
        let winobj_on = self.dispcnt & 0x8000 != 0;

        for x in 0..SCREEN_W {
            // Window selection
            let mask_in = if win_enabled {
                let (in0, in1) = (win0_on && self.in_window(0, x, y), win1_on && self.in_window(1, x, y));
                let inobj = winobj_on && self.line_obj_window[x];
                if in0 {
                    (self.winin & 0x3F) as u8
                } else if in1 {
                    ((self.winin >> 8) & 0x3F) as u8
                } else if inobj {
                    ((self.winout >> 8) & 0x3F) as u8
                } else {
                    (self.winout & 0x3F) as u8
                }
            } else {
                0x3F
            };

            // Find topmost BG/OBJ layer that's enabled and has a pixel.
            // We sort by priority then layer index. OBJ priorities tie-break above BG.
            let mut top_color = backdrop;
            let mut top_layer = 5u8; // 0..3 = BG0..3, 4 = OBJ, 5 = backdrop
            let mut top_priority = 4u8;
            for prio in 0..4u8 {
                if mask_in & 0x10 != 0 && self.line_obj[x].valid && self.line_obj[x].priority == prio {
                    top_color = self.line_obj[x].color;
                    top_layer = 4;
                    top_priority = prio;
                    break;
                }
                let mut found = false;
                for bg in 0..4 {
                    if mask_in & (1 << bg) == 0 { continue; }
                    if self.line_bg[bg][x].valid && self.line_bg[bg][x].priority == prio {
                        top_color = self.line_bg[bg][x].color;
                        top_layer = bg as u8;
                        top_priority = prio;
                        found = true;
                        break;
                    }
                }
                if found { break; }
            }
            let _ = top_priority;

            // Special effects
            let effects_allowed = mask_in & 0x20 != 0;
            let bldcnt = self.bldcnt;
            let mode = (bldcnt >> 6) & 3;
            let final_color = if effects_allowed && (mode != 0 || (top_layer == 4 && self.line_obj[x].semi_transparent)) {
                self.apply_blend(x, top_layer, top_color, mode, mask_in)
            } else {
                top_color
            };

            self.framebuffer[y * SCREEN_W + x] = rgb555_to_argb(final_color);
        }
        // Green-swap (GREEN_SWAP register, 0x4000002 bit 0): swap the green
        // channel of each adjacent pixel pair on the line.
        if self.green_swap & 1 != 0 {
            for x in (0..SCREEN_W).step_by(2) {
                let i = y * SCREEN_W + x;
                let g0 = self.framebuffer[i] & 0x0000_FF00;
                let g1 = self.framebuffer[i + 1] & 0x0000_FF00;
                self.framebuffer[i] = (self.framebuffer[i] & 0xFFFF_00FF) | g1;
                self.framebuffer[i + 1] = (self.framebuffer[i + 1] & 0xFFFF_00FF) | g0;
            }
        }
    }

    fn in_window(&self, win: usize, x: usize, y: usize) -> bool {
        let h = self.winh[win];
        let v = self.winv[win];
        let x1 = (h >> 8) as usize;
        let mut x2 = (h & 0xFF) as usize;
        let y1 = (v >> 8) as usize;
        let mut y2 = (v & 0xFF) as usize;
        if x2 > 240 || x1 > x2 { x2 = 240; }
        if y2 > 160 || y1 > y2 { y2 = 160; }
        x >= x1 && x < x2 && y >= y1 && y < y2
    }

    fn apply_blend(&self, x: usize, top_layer: u8, top_color: u16, mode: u16, mask_in: u8) -> u16 {
        let bldcnt = self.bldcnt;
        let top_target = (bldcnt & 0x3F) as u8;
        let bot_target = ((bldcnt >> 8) & 0x3F) as u8;

        let layer_bit = |l: u8| -> u8 {
            if l < 4 { 1 << l } else if l == 4 { 0x10 } else { 0x20 }
        };

        // OBJ semi-transparent forces alpha blend if behind a 2nd target layer
        let semi = top_layer == 4 && self.line_obj[x].semi_transparent;
        let top_is_first = (layer_bit(top_layer) & top_target) != 0;

        // Find layer just below top — walk priorities OBJ-first then BG0..3 at each prio.
        // Layers hidden by the active window (mask_in) don't participate.
        let mut second_layer = 5u8;
        let mut second_color = u16::from_le_bytes([self.palette[0], self.palette[1]]);
        let mut found_top = false;
        'outer: for prio in 0..4u8 {
            if mask_in & 0x10 != 0 && self.line_obj[x].valid && self.line_obj[x].priority == prio {
                if !found_top && top_layer == 4 {
                    found_top = true;
                } else if found_top {
                    second_layer = 4; second_color = self.line_obj[x].color;
                    break 'outer;
                }
            }
            for bg in 0..4 {
                if mask_in & (1 << bg) == 0 { continue; }
                if self.line_bg[bg][x].valid && self.line_bg[bg][x].priority == prio {
                    if !found_top && top_layer == bg as u8 {
                        found_top = true;
                    } else if found_top {
                        second_layer = bg as u8; second_color = self.line_bg[bg][x].color;
                        break 'outer;
                    }
                }
            }
        }
        let second_is_target = (layer_bit(second_layer) & bot_target) != 0;

        if semi {
            // Semi-transparent OBJs always alpha-blend with the layer below
            // when that layer is a second target — independent of BLDCNT mode.
            // If second target is invalid, the OBJ is drawn normally (the
            // brightness effects do NOT apply to semi-transparent OBJs).
            return if second_is_target {
                blend_alpha(top_color, second_color, self.bldalpha)
            } else {
                top_color
            };
        }
        if !top_is_first {
            return top_color;
        }
        match mode {
            1 => {
                if second_is_target {
                    blend_alpha(top_color, second_color, self.bldalpha)
                } else { top_color }
            }
            2 => brightness_inc(top_color, self.bldy),
            3 => brightness_dec(top_color, self.bldy),
            _ => top_color,
        }
    }
}

pub fn rgb555_to_argb(c: u16) -> u32 {
    let r5 = (c & 0x1F) as u32;
    let g5 = ((c >> 5) & 0x1F) as u32;
    let b5 = ((c >> 10) & 0x1F) as u32;
    let r8 = (r5 << 3) | (r5 >> 2);
    let g8 = (g5 << 3) | (g5 >> 2);
    let b8 = (b5 << 3) | (b5 >> 2);
    0xFF000000 | (b8 << 16) | (g8 << 8) | r8
}

pub fn sign_extend_28(v: i32) -> i32 {
    let v = (v as u32) & 0x0FFF_FFFF;
    if v & 0x0800_0000 != 0 {
        (v | 0xF000_0000) as i32
    } else {
        v as i32
    }
}

fn blend_alpha(top: u16, bot: u16, alpha: u16) -> u16 {
    let eva = (alpha & 0x1F).min(16) as u32;
    let evb = ((alpha >> 8) & 0x1F).min(16) as u32;
    let tr = (top & 0x1F) as u32;
    let tg = ((top >> 5) & 0x1F) as u32;
    let tb = ((top >> 10) & 0x1F) as u32;
    let br = (bot & 0x1F) as u32;
    let bg = ((bot >> 5) & 0x1F) as u32;
    let bb = ((bot >> 10) & 0x1F) as u32;
    let r = ((tr * eva + br * evb) >> 4).min(31);
    let g = ((tg * eva + bg * evb) >> 4).min(31);
    let b = ((tb * eva + bb * evb) >> 4).min(31);
    (r | (g << 5) | (b << 10)) as u16
}

fn brightness_inc(c: u16, ev: u16) -> u16 {
    let ev = ev.min(16) as u32;
    let r = (c & 0x1F) as u32;
    let g = ((c >> 5) & 0x1F) as u32;
    let b = ((c >> 10) & 0x1F) as u32;
    let r = r + (((31 - r) * ev) >> 4);
    let g = g + (((31 - g) * ev) >> 4);
    let b = b + (((31 - b) * ev) >> 4);
    (r | (g << 5) | (b << 10)) as u16
}

fn brightness_dec(c: u16, ev: u16) -> u16 {
    let ev = ev.min(16) as u32;
    let r = (c & 0x1F) as u32;
    let g = ((c >> 5) & 0x1F) as u32;
    let b = ((c >> 10) & 0x1F) as u32;
    let r = r - ((r * ev) >> 4);
    let g = g - ((g * ev) >> 4);
    let b = b - ((b * ev) >> 4);
    (r | (g << 5) | (b << 10)) as u16
}
