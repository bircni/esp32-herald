//! Panel memory layouts: how a [`Frame`] is laid out in a display
//! controller's memory. Here rather than in the board crates so they are
//! tested on the host.
//!
//! Every black-and-white panel so far stores rows of its own long side, 8
//! pixels per byte with the first one in the top bit, a set bit for white.
//! A [`Geometry`] says how big the panel is and whether it scans its rows
//! mirrored; [`pack`] turns any frame into that memory.

use super::Frame;

/// A black-and-white panel's memory, in its own landscape orientation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Pixels per row (the panel's long side), a multiple of 8.
    pub cols: usize,
    pub rows: usize,
    /// The panel scans its rows right to left: a row's first pixel is the
    /// lowest bit of its last byte.
    pub mirrored: bool,
}

impl Geometry {
    #[must_use]
    pub const fn row_bytes(self) -> usize {
        self.cols / 8
    }

    /// Size of a whole picture in the panel's memory.
    #[must_use]
    pub const fn bytes(self) -> usize {
        self.row_bytes() * self.rows
    }
}

/// The `CrowPanel` 5.79" (two SSD1683 in cascade): 272 rows of 792 pixels,
/// scanned mirrored.
pub const SSD1683_CASCADE: Geometry = Geometry {
    cols: 792,
    rows: 272,
    mirrored: true,
};

/// The reTerminal E1001's 7.5" panel (UC8179): 480 rows of 800 pixels.
pub const UC8179_800X480: Geometry = Geometry {
    cols: 800,
    rows: 480,
    mirrored: false,
};

/// `frame` in the memory of a panel shaped like `g`.
///
/// A frame wider than high is drawn the panel's own way round, a taller
/// one turned a quarter clockwise. `upside_down` turns the picture, for a
/// board standing the other way round. Parts of the frame outside the
/// panel are left out.
#[must_use]
pub fn pack(frame: &Frame, g: Geometry, upside_down: bool) -> Vec<u8> {
    let (cols, rows, row_bytes) = (g.cols, g.rows, g.row_bytes());
    let mut out = vec![0xFF; g.bytes()];
    let landscape = frame.width() > frame.height();
    let (w, h) = if landscape {
        (cols, rows)
    } else {
        (rows, cols)
    };
    for y in 0..h.min(frame.height() as usize) {
        for x in 0..w.min(frame.width() as usize) {
            if !frame.black(x as i32, y as i32) {
                continue;
            }
            let (col, row) = match (landscape, upside_down) {
                // Landscape is the panel's own way round.
                (true, false) => (x, y),
                (true, true) => (cols - 1 - x, rows - 1 - y),
                // Upright x runs along the panel's rows, y along its
                // columns.
                (false, false) => (y, rows - 1 - x),
                (false, true) => (cols - 1 - y, x),
            };
            let col = if g.mirrored { cols - 1 - col } else { col };
            out[row * row_bytes + col / 8] &= !(0x80 >> (col % 8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: usize = SSD1683_CASCADE.row_bytes();

    fn blacks(p: &[u8]) -> usize {
        p.iter().filter(|b| **b != 0xFF).count()
    }

    #[test]
    fn corners_map_to_the_mirrored_panel() {
        let mut f = Frame::blank(272, 792);
        f.set_black(0, 0);
        let p = pack(&f, SSD1683_CASCADE, false);
        // Upright top-left: panel row 271, column 0, stored mirrored in the
        // last byte's lowest bit.
        assert_eq!(p[271 * ROW + 98], !0x01);
        assert_eq!(blacks(&p), 1);
        let p = pack(&f, SSD1683_CASCADE, true);
        assert_eq!(p[0], 0x7F, "upside down: panel row 0, column 791");

        let mut f = Frame::blank(792, 272);
        f.set_black(0, 0);
        let p = pack(&f, SSD1683_CASCADE, false);
        assert_eq!(p[98], !0x01, "landscape: panel row 0, column 0");
        assert_eq!(blacks(&p), 1);
        let p = pack(&f, SSD1683_CASCADE, true);
        assert_eq!(p[271 * ROW], 0x7F);
    }

    #[test]
    fn corners_map_to_the_plain_panel() {
        let g = UC8179_800X480;
        assert_eq!(g.bytes(), 48_000);
        let mut f = Frame::blank(800, 480);
        f.set_black(0, 0);
        f.set_black(799, 479);
        let p = pack(&f, g, false);
        assert_eq!(p[0], 0x7F, "top-left: first bit of the first byte");
        assert_eq!(p[g.bytes() - 1], 0xFE, "bottom-right: last bit");
        assert_eq!(blacks(&p), 2);

        let mut f = Frame::blank(800, 480);
        f.set_black(1, 0);
        let p = pack(&f, g, true);
        assert_eq!(p[g.bytes() - 1], 0xFD, "upside down: second to last bit");

        // Upright, the frame's top-left is the panel's bottom-left.
        let mut f = Frame::blank(480, 800);
        f.set_black(0, 0);
        let p = pack(&f, g, false);
        assert_eq!(p[479 * 100], 0x7F);
    }

    #[test]
    fn white_frames_stay_white() {
        let p = pack(&Frame::blank(800, 480), UC8179_800X480, false);
        assert_eq!(blacks(&p), 0);
        assert_eq!(p.len(), 48_000);
    }
}
