//! A Good Measure artwork, drawn at native size: the lamp-lit studio, the
//! string-lit backyard stage, the family crowd as sprites, and the lettering.
//! Every pixel here is original and produced by this code.
pub(super) const WIDTH: usize = 256;
pub(super) const HEIGHT: usize = 152;
pub(super) const STUDIO_RGB: [[u16; 3]; 16] = [
    [5, 3, 9],
    [7, 6, 10],
    [6, 8, 13],
    [8, 13, 17],
    [12, 18, 21],
    [19, 24, 25],
    [8, 5, 5],
    [12, 7, 6],
    [17, 10, 7],
    [21, 14, 9],
    [24, 18, 12],
    [28, 22, 15],
    [30, 26, 19],
    [16, 7, 6],
    [21, 10, 6],
    [10, 13, 11],
];
/// The yard keeps browns 6 to 11 and rust 14 on the guitarist.
/// Lawn green, teal shade and the night sky belong to the yard.
pub(super) const YARD_RGB: [[u16; 3]; 16] = [
    [4, 4, 11],
    [5, 6, 13],
    [8, 9, 17],
    [11, 13, 20],
    [17, 20, 24],
    [5, 11, 11],
    [8, 5, 6],
    [13, 8, 6],
    [18, 11, 7],
    [22, 15, 9],
    [26, 19, 12],
    [29, 24, 15],
    [31, 29, 21],
    [17, 7, 7],
    [25, 13, 6],
    [8, 15, 9],
];
/// A cream paper label over a charcoal shell, sitting on the studio desk.
pub(super) fn tape() -> Canvas {
    let mut c = Canvas(vec![7; WIDTH * HEIGHT]);
    for y in (0..152).step_by(24) {
        c.rect(0, y, 256, 2, 6);
        c.rect(0, y + 2, 256, 1, 8);
        for x in (0..256).step_by(64) {
            c.rect(x, y + 10, 33, 1, 8);
            c.rect(x + 21, y + 16, 14, 1, 6);
        }
    }
    c.rect(32, 22, 202, 121, 6);
    c.rect(28, 18, 202, 121, 0);
    c.rect(26, 20, 206, 116, 0);
    c.rect(27, 19, 202, 115, 3);
    c.rect(28, 20, 200, 113, 1);
    c.rect(32, 24, 192, 104, 2);
    c.rect(40, 32, 176, 72, 11);
    c.rect(41, 33, 174, 68, 12);
    c.rect(40, 54, 176, 7, 14);
    c.rect(40, 61, 176, 6, 13);
    c.rect(40, 67, 176, 7, 8);
    c.rect(40, 74, 176, 15, 7);
    c.rect(40, 89, 176, 4, 10);
    c.rect(48, 37, 16, 13, 13);
    for (x, y, text, color) in [
        (52, 40, "A", 12),
        (72, 40, "HOME SESSION", 6),
        (184, 40, "C60", 6),
        (104, 94, "STEREO", 7),
    ] {
        for (i, ch) in text.bytes().enumerate() {
            if let Some(shape) = glyph(ch) {
                for (dy, bits) in shape.iter().enumerate() {
                    for dx in 0..8 {
                        if bits & (128 >> dx) != 0 {
                            c.dot(x + 8 * i as i32 + dx, y + dy as i32, color);
                        }
                    }
                }
            }
        }
    }
    c.rect(72, 57, 112, 32, 3);
    c.rect(74, 58, 108, 29, 0);
    c.rect(108, 63, 40, 18, 4);
    for x in (110..148).step_by(6) {
        c.rect(x, 63, 1, 4, 1);
    }
    for x in [88, 168] {
        c.oval(x, 72, 16, 16, 0);
        c.oval(x, 72, 12, 12, 11);
        c.oval(x, 72, 10, 10, 12);
        c.oval(x, 72, 8, 8, 1);
        for (dx, dy) in [(0, -7), (6, -4), (6, 4), (0, 7), (-6, 4), (-6, -4)] {
            c.rect(x + dx - 1, 72 + dy - 1, 3, 3, 11);
        }
    }
    for y in 0..24 {
        c.rect(
            72 - y / 3,
            110 + y,
            112 + 2 * (y / 3),
            1,
            if y == 0 { 4 } else { 3 },
        );
    }
    for x in [80, 176] {
        c.oval(x, 125, 5, 5, 1);
        c.oval(x, 126, 4, 4, 0);
    }
    for x in [96, 152] {
        c.rect(x, 118, 8, 6, 1);
    }
    for (x, y) in [(33, 26), (222, 26), (33, 126), (222, 126), (128, 109)] {
        c.oval(x, y, 3, 3, 0);
        c.oval(x, y, 2, 2, 5);
        c.line(x - 1, y - 1, x + 1, y + 1, 2);
    }
    c
}

pub(super) struct Canvas(pub Vec<u8>);
impl Canvas {
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u8) {
        for row in y.max(0)..(y + h).min(HEIGHT as i32) {
            let left = x.clamp(0, WIDTH as i32) as usize;
            let right = (x + w).clamp(0, WIDTH as i32) as usize;
            self.0[row as usize * WIDTH + left..row as usize * WIDTH + right].fill(c);
        }
    }
    fn line(&mut self, x: i32, y: i32, end_x: i32, end_y: i32, c: u8) {
        let dx = end_x - x;
        let dy = end_y - y;
        let steps = dx.abs().max(dy.abs());
        for i in 0..=steps {
            self.rect(
                x + dx * i / steps.max(1),
                y + dy * i / steps.max(1),
                1,
                1,
                c,
            );
        }
    }
    fn oval(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, c: u8) {
        for y in -ry..=ry {
            for x in -rx..=rx {
                if x * x * ry * ry + y * y * rx * rx <= rx * rx * ry * ry {
                    self.rect(cx + x, cy + y, 1, 1, c);
                }
            }
        }
    }
    fn dot(&mut self, x: i32, y: i32, c: u8) {
        self.rect(x, y, 1, 1, c);
    }
    fn get(&self, x: i32, y: i32) -> u8 {
        if (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
            self.0[y as usize * WIDTH + x as usize]
        } else {
            0
        }
    }
    fn yard(&mut self) {
        // Night sky: deep blue overhead, lighter toward the horizon, ordered dither.
        for y in 0..72 {
            for x in 0..256 {
                let c = if y < 22 {
                    1
                } else if y < 40 {
                    if (x + y) % 2 == 0 && y > 30 {
                        2
                    } else if y > 30 {
                        1
                    } else if (x * 3 + y) % 5 == 0 {
                        2
                    } else {
                        1
                    }
                } else if y < 56 {
                    if (x + y) % 2 == 0 || y > 48 { 2 } else { 1 }
                } else if (x + y) % 2 == 0 && y < 62 {
                    3
                } else if y < 62 {
                    2
                } else {
                    3
                };
                self.dot(x, y, c);
            }
        }
        for (x, y) in [
            (18, 6),
            (47, 15),
            (71, 4),
            (96, 12),
            (139, 3),
            (162, 14),
            (183, 7),
            (231, 30),
            (12, 33),
            (58, 38),
            (246, 9),
            (120, 24),
        ] {
            self.dot(x, y, 4);
        }
        for (x, y) in [(84, 28), (151, 30), (205, 41)] {
            self.dot(x, y, 12);
        }
        // A crescent moon.
        self.oval(214, 16, 7, 7, 11);
        self.oval(211, 14, 6, 6, 12);
        self.oval(218, 13, 6, 6, 1);
        // The house beyond the yard, its kitchen and porch windows lit.
        for row in 0..14 {
            self.rect(
                26 - row,
                40 + row,
                58 + row * 2,
                1,
                if row == 0 { 7 } else { 6 },
            );
        }
        self.rect(18, 46, 60, 1, 7);
        self.rect(14, 54, 68, 26, 2);
        for y in (56..80).step_by(3) {
            self.rect(14, y, 68, 1, 1);
        }
        for (x, w) in [(20, 12), (40, 12), (62, 12)] {
            self.rect(x, 58, w, 10, 7);
            self.rect(x + 1, 59, w - 2, 8, 11);
            self.rect(x + 1, 59, w - 2, 2, 12);
            self.rect(x + w / 2, 59, 1, 8, 9);
            self.rect(x + 1, 63, w - 2, 1, 9);
        }
        self.rect(60, 30, 6, 12, 6);
        // Tree masses on both sides: teal shade, warm leaves near the bulbs.
        for (cx, cy, rx, ry) in [
            (212, 52, 30, 26),
            (246, 40, 22, 34),
            (186, 62, 16, 14),
            (4, 50, 14, 30),
            (100, 60, 12, 10),
        ] {
            self.oval(cx, cy, rx, ry, 5);
        }
        for (cx, cy, r) in [
            (198, 40, 7),
            (224, 34, 8),
            (240, 22, 6),
            (186, 54, 5),
            (6, 34, 5),
            (204, 60, 6),
            (250, 56, 6),
        ] {
            for y in -r..=r {
                for x in -r..=r {
                    if x * x + y * y <= r * r
                        && (x + y + cx) % 2 == 0
                        && self.get(cx + x, cy + y) == 5
                    {
                        self.dot(cx + x, cy + y, 15);
                    }
                }
            }
        }
        for (x, y) in [
            (196, 36),
            (222, 30),
            (229, 38),
            (190, 52),
            (238, 20),
            (209, 58),
        ] {
            self.dot(x, y, 10);
            self.dot(x + 1, y + 1, 9);
        }
        self.rect(214, 70, 5, 14, 6);
        self.rect(244, 70, 4, 14, 6);
        // A board fence, lit warm along its tops.
        self.rect(0, 74, 256, 22, 7);
        for x in (0..256).step_by(8) {
            self.rect(x, 74, 1, 22, 6);
            self.rect(x + 1, 72, 6, 2, 8);
            self.rect(x + 2, 71, 4, 1, 9);
        }
        self.rect(0, 80, 256, 2, 8);
        self.rect(0, 90, 256, 2, 8);
        for x in (3..256).step_by(8) {
            if (x / 8) % 3 != 1 {
                self.rect(x, 76, 2, 3, 8);
            }
        }
        // The lawn, cooler at the edges and warmer in the stage light.
        for y in 96..152 {
            for x in 0..256 {
                let dx = (x - 132) as f64 / 120.0;
                let dy = (y - 120) as f64 / 40.0;
                let lit = dx * dx + dy * dy;
                let c = if y < 99 {
                    5
                } else if lit < 0.45 {
                    if (x + y) % 4 == 0 { 9 } else { 15 }
                } else if lit < 1.1 {
                    15
                } else if (x + y) % 2 == 0 {
                    5
                } else {
                    15
                };
                self.dot(x, y, c);
            }
        }
        for (x, y) in [
            (14, 128),
            (40, 140),
            (70, 104),
            (196, 138),
            (232, 122),
            (176, 146),
            (24, 108),
            (242, 146),
        ] {
            self.line(x, y, x - 2, y - 3, 5);
            self.line(x, y, x + 2, y - 3, 9);
        }
        // Stage: a low wooden deck with plank seams and a lit edge.
        self.rect(86, 118, 92, 8, 8);
        for x in (86..178).step_by(11) {
            self.rect(x, 118, 1, 8, 7);
        }
        self.rect(86, 118, 92, 1, 10);
        self.rect(86, 126, 92, 6, 7);
        self.rect(86, 126, 92, 1, 9);
        for x in [90, 130, 172] {
            self.rect(x, 127, 2, 5, 6);
        }
        self.rect(86, 132, 92, 1, 6);
        // A little practice amp with a lit knob row, and a floor lamp.
        self.rect(160, 98, 16, 20, 6);
        self.rect(162, 102, 12, 14, 2);
        for y in (103..116).step_by(2) {
            self.rect(162, y, 12, 1, 1);
        }
        self.rect(160, 98, 16, 2, 9);
        for x in [163, 167, 171] {
            self.dot(x, 100, 12);
        }
        self.rect(96, 72, 2, 46, 6);
        self.rect(97, 72, 1, 46, 8);
        for row in 0..7 {
            self.rect(
                93 - row / 2,
                66 + row,
                9 + row,
                1,
                if row > 4 { 12 } else { 14 },
            );
        }
        self.rect(93, 116, 9, 2, 6);
        // String lights: three catenaries from poles to the trees.
        self.rect(2, 24, 2, 50, 6);
        self.rect(252, 18, 2, 56, 6);
        for (x0, y0, x1, y1, sag) in [
            (3, 24, 128, 14, 12),
            (128, 14, 253, 18, 12),
            (3, 40, 253, 36, 22),
        ] {
            let mut bulb = 0;
            for x in x0..=x1 {
                let t = (x - x0) as f64 / (x1 - x0) as f64;
                let y = y0 as f64 + (y1 - y0) as f64 * t + sag as f64 * 4.0 * t * (1.0 - t);
                let y = y.round() as i32;
                self.dot(x, y, 6);
                if (x - x0) % 12 == 6 {
                    let c = [12, 14, 11][bulb % 3];
                    bulb += 1;
                    for (gx, gy) in [(-2, 2), (2, 2), (0, 5), (-1, 1), (1, 4)] {
                        let p = self.get(x + gx, y + gy);
                        if [1, 2, 3, 5].contains(&p) {
                            self.dot(x + gx, y + gy, if p == 5 { 15 } else { 3 });
                        }
                    }
                    self.rect(x, y + 1, 1, 1, 6);
                    self.rect(x - 1, y + 2, 3, 2, c);
                    self.dot(x, y + 2, 12);
                }
            }
        }
        // A plaid blanket at the front for the kids.
        for y in 134..150 {
            for x in 88..170 {
                let lx = x - 88;
                let ly = y - 134;
                let c = if lx % 10 < 2 || ly % 8 < 2 { 11 } else { 13 };
                if (ly + lx / 3) >= 0 {
                    self.dot(x, y, c);
                }
            }
        }
        self.rect(88, 149, 82, 1, 7);
    }
    fn studio(&mut self) {
        // Keep the wall behind the rust shirt dark. A warm patch of light
        // reaches the desk, with cool spill from the sash on the other side.
        self.rect(0, 0, 256, 116, 6);
        for x in (0..256).step_by(16) {
            self.rect(x, 0, 1, 115, 1);
            self.rect(x + 1, 0, 1, 115, 7);
        }
        self.rect(0, 5, 256, 2, 1);
        self.rect(0, 7, 256, 1, 7);
        // A recessed panel frames the player. Keep the bevel clear of his
        // face and the pale frets, even when he turns to sing.
        self.rect(111, 16, 39, 93, 1);
        self.rect(113, 18, 35, 90, 2);
        self.rect(113, 18, 1, 90, 3);
        self.rect(154, 49, 28, 3, 1);
        self.rect(8, 9, 76, 71, 1);
        // Recessed sash, four panes, wet diagonal reflections.
        self.rect(12, 12, 69, 65, 6);
        self.rect(15, 15, 63, 59, 3);
        self.rect(15, 15, 63, 12, 2);
        self.rect(15, 49, 63, 19, 4);
        for (x, y) in [(19, 20), (36, 32), (43, 17), (54, 25), (67, 19), (75, 34)] {
            self.line(x, y, x - 2, y + 5, 4);
            self.dot(x - 2, y + 6, 5);
        }
        for (x, h) in [(17, 9), (25, 15), (32, 11), (40, 16), (54, 12), (68, 19)] {
            self.rect(x, 67 - h, 8, h, 2);
        }
        for (x, y) in [(21, 62), (27, 56), (30, 56), (42, 59), (58, 61), (71, 52)] {
            self.rect(x, y, 2, 2, 11);
        }
        self.rect(15, 67, 63, 7, 1);
        self.rect(44, 15, 3, 58, 1);
        self.rect(15, 42, 63, 3, 1);
        self.rect(15, 45, 63, 1, 4);
        self.rect(9, 74, 75, 4, 9);
        self.rect(9, 74, 75, 1, 5);
        self.rect(0, 116, 256, 36, 7);
        for y in [123, 137, 150] {
            self.rect(0, y, 256, 1, 8);
        }
        self.oval(49, 134, 46, 4, 6);
        self.oval(216, 126, 30, 3, 6);
        // A framed show print, a shelf of records and a paint-worn foot rail.
        self.rect(91, 21, 19, 29, 6);
        self.rect(93, 23, 15, 24, 10);
        self.rect(95, 25, 11, 12, 3);
        self.oval(101, 30, 3, 3, 11);
        self.line(95, 35, 105, 29, 5);
        self.rect(95, 40, 11, 1, 7);
        self.rect(95, 43, 6, 1, 7);
        self.rect(152, 46, 30, 3, 6);
        self.rect(152, 46, 30, 1, 9);
        for (x, h, c) in [(155, 15, 13), (159, 12, 9), (164, 18, 3), (169, 14, 7)] {
            self.rect(x, 46 - h, 3, h, c);
            self.rect(x, 44 - h, 2, 1, 11);
        }
        self.rect(0, 113, 256, 3, 6);
        self.rect(0, 112, 256, 1, 9);
        // Work desk, open notebook and broad lamp shade.
        for row in 0..22 {
            self.rect(26 - row, 77 + row, 20 + 2 * row, 1, 8);
            self.rect(29 - row / 2, 77 + row, 14 + row, 1, 9);
        }
        self.rect(13, 99, 78, 5, 6);
        self.rect(13, 99, 64, 1, 10);
        self.rect(20, 99, 40, 1, 12);
        self.rect(18, 104, 4, 30, 8);
        self.rect(82, 104, 4, 30, 8);
        self.rect(44, 95, 22, 4, 11);
        self.rect(45, 95, 9, 2, 12);
        self.rect(55, 95, 1, 3, 6);
        self.line(58, 94, 66, 92, 6);
        self.rect(23, 96, 13, 2, 7);
        self.line(29, 95, 30, 79, 11);
        self.line(30, 79, 37, 72, 10);
        for row in 0..7 {
            self.rect(
                31 - row,
                70 + row,
                10 + row * 2,
                1,
                if row == 6 { 12 } else { 14 },
            );
        }
        self.rect(32, 70, 8, 1, 11);
        self.rect(32, 77, 8, 2, 12);
        // A guitar rack above a low grille amp. The guitar he plays tonight
        // leaves its hook empty.
        self.rect(190, 25, 52, 3, 6);
        self.rect(190, 24, 52, 1, 9);
        self.rect(193, 92, 46, 34, 1);
        self.rect(196, 96, 40, 25, 3);
        for yy in (98..121).step_by(3) {
            self.rect(198, yy, 36, 1, 2);
        }
        for x in [201, 207, 213] {
            self.rect(x, 94, 2, 1, 11);
        }
        self.rect(193, 92, 46, 2, 9);
        self.rect(196, 123, 4, 2, 8);
        self.rect(233, 123, 4, 2, 8);
        self.rect(15, 106, 22, 11, 7);
        self.rect(18, 108, 15, 1, 8);
        self.rect(25, 110, 3, 1, 11);
        self.oval(185, 130, 11, 3, 1);
        self.oval(185, 129, 9, 2, 7);
        self.line(175, 130, 158, 119, 1);
        self.rect(90, 119, 81, 15, 13);
        for y in [120, 132] {
            self.rect(90, y, 81, 1, 10);
        }
        for x in (94..170).step_by(8) {
            self.oval(x, 126, 3, 3, 7);
            self.oval(x, 126, 1, 1, 10);
        }
        for y in (120..134).step_by(3) {
            self.rect(87, y, 3, 1, 10);
            self.rect(171, y, 3, 1, 10);
        }
    }
    /// The studio wall rack: the three guitars that are not in his hands.
    fn rack(&mut self, held: Guitar) {
        for (i, kind) in Guitar::ALL.into_iter().enumerate() {
            let cx = 200 + 16 * i as i32;
            self.rect(cx - 1, 27, 3, 2, 11);
            if kind != held {
                self.upright(kind, cx);
            }
        }
    }
    fn blit(&mut self, x0: i32, y0: i32, rows: &[&str]) {
        for (dy, row) in rows.iter().enumerate() {
            for (dx, ch) in row.bytes().enumerate() {
                let c = match ch {
                    b'.' => continue,
                    b'0' => 0,
                    b'1' => 1,
                    b'2' => 2,
                    b'3' => 3,
                    b'4' => 4,
                    b'5' => 5,
                    b'6' => 6,
                    b'7' => 7,
                    b'8' => 8,
                    b'9' => 9,
                    b'a' => 10,
                    b'b' => 11,
                    b'c' => 12,
                    b'd' => 13,
                    b'r' => 14,
                    _ => continue,
                };
                self.dot(x0 + dx as i32, y0 + dy as i32, c);
            }
        }
    }
    fn upright(&mut self, kind: Guitar, cx: i32) {
        // Headstock and continuous neck hanging from the hook right into the body.
        let head = if kind == Guitar::Acoustic { 9 } else { 1 };
        self.rect(cx - 2, 29, 5, 6, 6);
        self.rect(cx - 1, 30, 3, 4, head);
        self.dot(cx - 2, 30, 12);
        self.dot(cx - 2, 32, 12);
        self.dot(cx + 2, 30, 12);
        self.dot(cx + 2, 32, 12);
        // Continuous neck down to y=62 so there is zero gap above any body.
        self.rect(cx - 1, 35, 3, 27, 6);
        self.rect(cx, 35, 1, 27, 7);
        for fy in [39, 44, 49, 54] {
            self.dot(cx, fy, 11);
        }
        match kind {
            Guitar::Acoustic => {
                // Outline-first acoustic dreadnought with smooth waist.
                self.oval(cx, 60, 6, 5, 6);
                self.rect(cx - 5, 61, 11, 8, 6);
                self.oval(cx, 71, 8, 7, 6);
                self.oval(cx, 60, 5, 4, 10);
                self.rect(cx - 4, 61, 9, 8, 10);
                self.oval(cx, 71, 7, 6, 10);
                self.line(cx - 5, 58, cx - 6, 72, 11);
                self.oval(cx, 64, 2, 2, 1);
                self.rect(cx - 2, 73, 5, 2, 6);
                self.rect(cx - 1, 73, 3, 1, 12);
            }
            Guitar::Clean => {
                // Offset double-cut electric in lake blue with cream pickguard.
                self.oval(cx, 70, 7, 8, 6);
                self.rect(cx - 5, 58, 4, 9, 6);
                self.rect(cx + 2, 60, 4, 7, 6);
                self.rect(cx - 4, 62, 9, 6, 6);
                self.oval(cx, 70, 6, 7, 4);
                self.rect(cx - 4, 59, 2, 8, 4);
                self.rect(cx + 3, 61, 2, 6, 4);
                self.rect(cx - 3, 62, 7, 6, 4);
                self.oval(cx + 2, 70, 3, 5, 12);
                for y in [64, 68, 71] {
                    self.rect(cx - 2, y, 5, 1, 1);
                }
                self.rect(cx - 2, 74, 5, 1, 6);
                self.dot(cx + 3, 74, 6);
                self.dot(cx + 2, 76, 6);
            }
            Guitar::Driven => {
                // Single-cut oxblood electric with cream binding and humbuckers.
                self.oval(cx, 71, 8, 7, 6);
                self.oval(cx - 1, 62, 6, 5, 6);
                self.rect(cx - 6, 63, 12, 7, 6);
                self.oval(cx, 71, 7, 6, 12);
                self.oval(cx - 1, 62, 5, 4, 12);
                self.oval(cx, 71, 6, 5, 13);
                self.oval(cx - 1, 62, 4, 3, 13);
                self.rect(cx - 4, 63, 9, 7, 13);
                // Clean single cutaway notch on the upper right in wall brown (8).
                self.rect(cx + 2, 58, 4, 4, 8);
                self.rect(cx + 1, 61, 1, 2, 6);
                for y in [64, 69] {
                    self.rect(cx - 2, y, 5, 2, 12);
                    self.rect(cx - 1, y, 3, 1, 1);
                }
                self.rect(cx - 2, 74, 5, 1, 6);
                self.dot(cx + 3, 72, 12);
                self.dot(cx + 3, 75, 12);
            }
        }
    }
    fn guitarist(&mut self, pluck: bool, guitar: Guitar, sing: bool) {
        // Wooden stool tucked cleanly outside the boots so legs never cross shoes.
        self.rect(112, 110, 3, 18, 7);
        self.rect(112, 110, 1, 18, 6);
        self.rect(147, 110, 3, 18, 7);
        self.rect(149, 110, 1, 18, 6);
        self.rect(111, 107, 40, 4, 7);
        self.rect(111, 107, 40, 1, 9);
        self.rect(111, 110, 40, 1, 6);

        // Seated trousers (keeping check_outfit pixels (121,115)=8 and (140,115)=8).
        self.rect(117, 103, 28, 6, 7);
        self.rect(118, 104, 26, 4, 8);
        self.rect(117, 107, 9, 15, 7);
        self.rect(118, 107, 7, 15, 8);
        self.rect(136, 107, 9, 15, 7);
        self.rect(137, 107, 7, 15, 8);

        // Evenly planted dark leather boots at y=122..125 (keeping (119,124)=6).
        self.rect(114, 122, 12, 4, 6);
        self.rect(116, 122, 8, 1, 7);
        self.rect(136, 122, 12, 4, 6);
        self.rect(138, 122, 8, 1, 7);

        // Rust sweater torso & shoulders (keeping (129,77)=14).
        self.oval(130, 89, 15, 16, 13);
        self.oval(130, 88, 14, 15, 14);
        self.rect(115, 76, 30, 11, 14);
        self.rect(116, 74, 28, 3, 14);
        // Subtle sweater hem & crew collar shading.
        self.rect(118, 102, 24, 2, 13);
        self.rect(125, 72, 10, 3, 13);

        // Matt's head & portrait (x=119..139, y=44..72): full warm sandy-brown hair,
        // rectangular dark glasses with light blue lenses and glint, full ginger beard.
        const MATT_HEAD: &[&str] = &[
            "......777777777......",
            "....7788899988877....",
            "...788999889998887...",
            "..78899888889988877..",
            "..78888998888888877..",
            "..7888888888888877...",
            "..7887bbbbbbba7887...",
            "..787bbbbbbbbba787...",
            "..787b777bb777a787...",
            "..78abbbbbbbbba787...",
            ".a11111111111111111a.",
            ".ab1c44341b1c44341aa.",
            ".ab1444341b1444341aa.",
            ".aa1111111a1111111aa.",
            "..aabbbbbaabbbbbaaa..",
            "..arbbbbbaabbbbbrra..",
            "..arrbbbbbbbbbbbrra..",
            "..arrrrrrrrrrrrrrra..",
            "..arrrrrr...rrrrrra..",
            "...arrrr.....rrrra...",
            "...arrrrrrrrrrrrra...",
            "....drrrrrrrrrrrd....",
            ".....drrrrrrrrrd.....",
            "......ddrrrrrdd......",
            ".......daaaaad.......",
            ".......aaaaaaa.......",
            ".......aaaaaaa.......",
        ];
        self.blit(119, 44, MATT_HEAD);
        // Mouth under the mustache: closed smile at rest, open on sung notes.
        if sing {
            self.rect(127, 62, 5, 3, 1);
            self.rect(128, 62, 3, 1, 12);
        } else {
            self.rect(127, 62, 5, 2, 11);
            self.rect(127, 63, 5, 1, 13);
            self.dot(126, 62, 13);
            self.dot(132, 62, 13);
        }

        // Back half of fretting arm (right side, going down toward elbow behind neck).
        self.rect(143, 77, 5, 14, 14);
        self.rect(147, 78, 1, 13, 13);
        self.rect(142, 79, 1, 10, 13);

        // Held guitar across his lap (body low-left, clean 2:1 neck up-right).
        self.held(guitar);

        // Connected fretting forearm & hand wrapping cleanly underneath mid-fretboard!
        self.rect(143, 89, 5, 5, 14);
        self.rect(144, 93, 4, 1, 13);
        self.rect(141, 90, 3, 4, 13);
        // Fingers curling around the bottom/front of the fretboard at x=140..145, y=86..90.
        self.rect(140, 87, 5, 4, 11);
        self.rect(140, 90, 5, 1, 10);
        self.dot(141, 86, 11);
        self.dot(143, 86, 11);
        self.dot(141, 89, 10);
        self.dot(143, 89, 10);

        // Connected strumming arm (left side) draping naturally OVER the lower bout!
        self.rect(112, 77, 5, 11, 14);
        self.rect(111, 79, 1, 9, 13);
        self.rect(116, 80, 1, 7, 13);
        // Forearm angling across the upper-left edge of the guitar to the wrist.
        self.rect(112, 86, 6, 4, 14);
        self.rect(115, 88, 6, 4, 14);
        self.rect(112, 90, 8, 1, 13);
        self.rect(118, 89, 3, 3, 13); // cuff shadow
        // Strumming hand poised cleanly over the strings by the soundhole (dips on pluck).
        let hy = if pluck { 94 } else { 91 };
        self.rect(120, hy, 4, 4, 11);
        self.rect(120, hy + 3, 4, 1, 10);
        self.dot(121, hy + 4, 6);
        self.dot(122, hy + 4, 6);
        self.dot(123, hy + 4, 6);
    }
    /// Clean, hand-pixelled guitar across Matt's lap (x=108..158, y=79..106).
    /// Full cohesive body on the left, straight 2:1 fretboard extending cleanly
    /// past the fretting hand into an angled headstock with tuning pegs.
    fn held(&mut self, guitar: Guitar) {
        match guitar {
            Guitar::Acoustic => {
                // Full spruce dreadnought silhouette with continuous dark outline,
                // centered soundhole, bright saddle bridge, and long straight neck.
                const ACOUSTIC: &[&str] = &[
                    "............................................66666.",
                    "...........................................69c9c96",
                    "..........................................66999996",
                    ".........................................67766666.",
                    ".......................................66776......",
                    ".....................................667766.......",
                    "...................................667c76.........",
                    ".................................6677766..........",
                    "...............................6677766............",
                    ".............................667c766..............",
                    "...................666666..6677766................",
                    "..........666666666bbbaaa6677766..................",
                    "....666666bbbaaaaaaaaaaaa67766....................",
                    "..66bbbbaaaaaaaaaaaaaaaaaa766.....................",
                    ".6bbaaaaaaaaaaaaaaaaa71117aa6.....................",
                    ".6baaa6caaaaaaaaaaaa11111aaa6.....................",
                    "6baaaa6caaaaaaaaaaaa11111aaaa6....................",
                    "6aaaaa6caaaaaaaaaaaaa71117aaa6....................",
                    "6aaaaa6caaaaaaaaaaaaaa9999aaa6....................",
                    "6aaaaa6caaaaaaaaaaaaa9999aaa6.....................",
                    "69aaaa66aaaaaaaa99aaa999aaa6......................",
                    ".69aaaaaaaaaaaa99999999aaa6.......................",
                    ".699aaaaaaaaaa999669999996........................",
                    "..699999999999966..666666.........................",
                    "...666666666666...................................",
                ];
                self.blit(108, 79, ACOUSTIC);
                // Continuous bright steel strings from bridge across soundhole up fretboard!
                self.line(115, 94, 149, 82, 12);
                self.line(115, 96, 149, 84, 11);
            }
            Guitar::Clean => {
                // Lake-blue offset double-cut electric with cream pickguard and pickups.
                const CLEAN: &[&str] = &[
                    "............................................66666.",
                    "...........................................61c1c16",
                    "..........................................66111116",
                    ".........................................67766666.",
                    ".......................................66776......",
                    ".....................................667766.......",
                    "...................................667c76.........",
                    ".................................6677766..........",
                    "...............................6677766............",
                    ".............................667c766..............",
                    "......................6666.6677766................",
                    ".....................64444677766..................",
                    "....66666666.........644467766....................",
                    "..66444444446666666666444666......................",
                    ".6444444444444444444444446........................",
                    ".64446c444cc1cc1cc1cc44446........................",
                    "644446c44ccc1cc1cc1ccc44446.......................",
                    "644446c44ccc1cc1cc1ccc44446.......................",
                    "644446c444ccccccccccc44446........................",
                    "644446644444ccccccc444446.........................",
                    ".64444444444444444444466..........................",
                    "..64444444444444444666............................",
                    "...6666666666666666...............................",
                ];
                self.blit(108, 79, CLEAN);
                self.line(114, 94, 149, 82, 12);
                self.line(114, 96, 149, 84, 11);
            }
            Guitar::Driven => {
                // Oxblood single-cut electric with cream binding and twin humbuckers.
                const DRIVEN: &[&str] = &[
                    "............................................66666.",
                    "...........................................61c1c16",
                    "..........................................66111116",
                    ".........................................67766666.",
                    ".......................................66776......",
                    ".....................................667766.......",
                    "...................................667c76.........",
                    ".................................6677766..........",
                    "...............................6677766............",
                    ".............................667c766..............",
                    "...................666666..6677766................",
                    "..........666666666cccddd6677766..................",
                    "....666666cccdddddddddddd67766....................",
                    "..66cccdddddddddddddddddd666......................",
                    ".6ccddddddddddddddddddddc6........................",
                    ".6cddd11dddc1c1ddc1c1dddc6........................",
                    "6cdddd11dddc1c1ddc1c1ddddc6.......................",
                    "6cdddd11dddc1c1ddc1c1ddddc6.......................",
                    "6cdddd11dddddddddddddddddc6.......................",
                    "6cddddddddddddddddddddddcc6.......................",
                    ".6cddddddddddddddddddddcc6........................",
                    "..6ccddddddddddddddcccc66.........................",
                    "...66cccccccccccccc6666...........................",
                    ".....66666666666666...............................",
                ];
                self.blit(108, 79, DRIVEN);
                self.line(115, 94, 149, 82, 12);
                self.line(115, 96, 149, 84, 11);
            }
        }
    }
}

/// The three guitars on the rack, one for each feel of song: a steel-string
/// acoustic dreadnought, a cream offset electric played clean and a dark red
/// single-cut played through the drive. The order follows the feel byte.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Guitar {
    Acoustic,
    Clean,
    Driven,
}
impl Guitar {
    pub(super) const ALL: [Guitar; 3] = [Guitar::Acoustic, Guitar::Clean, Guitar::Driven];
}

pub(super) fn studio(pluck: bool, guitar: Guitar, sing: bool) -> Canvas {
    let mut canvas = Canvas(vec![0; WIDTH * HEIGHT]);
    canvas.studio();
    canvas.rack(guitar);
    canvas.guitarist(pluck, guitar, sing);
    canvas
}
pub(super) fn yard(pluck: bool, guitar: Guitar, sing: bool) -> Canvas {
    let mut canvas = Canvas(vec![0; WIDTH * HEIGHT]);
    canvas.yard();
    canvas.guitarist(pluck, guitar, sing);
    canvas
}

/// One 8x8 1bpp glyph, row y in byte y, leftmost pixel in bit 7.
pub(super) fn glyph(c: u8) -> Option<[u8; 8]> {
    let rows: [u8; 7] = match c {
        b'A'..=b'Z' => {
            let font = crate::scene_tiles::lettering();
            let mut out = [0; 8];
            for (y, row) in out.iter_mut().enumerate().take(7) {
                *row = font[(c - b'A' + 1) as usize][y * 2];
            }
            return Some(out);
        }
        b' ' => return Some([0; 8]),
        b'0' => [14, 17, 19, 21, 25, 17, 14],
        b'1' => [4, 12, 4, 4, 4, 4, 14],
        b'2' => [14, 17, 1, 2, 4, 8, 31],
        b'3' => [31, 2, 4, 2, 1, 17, 14],
        b'4' => [2, 6, 10, 18, 31, 2, 2],
        b'5' => [31, 16, 30, 1, 1, 17, 14],
        b'6' => [6, 8, 16, 30, 17, 17, 14],
        b'7' => [31, 1, 2, 4, 8, 8, 8],
        b'8' => [14, 17, 17, 14, 17, 17, 14],
        b'9' => [14, 17, 17, 15, 1, 2, 12],
        b'#' => [10, 10, 31, 10, 31, 10, 10],
        b'm' => [0, 0, 26, 21, 21, 21, 21],
        b'.' => [0, 0, 0, 0, 0, 12, 12],
        b',' => [0, 0, 0, 0, 12, 4, 8],
        b'\'' => [4, 4, 8, 0, 0, 0, 0],
        b'-' => [0, 0, 0, 31, 0, 0, 0],
        b'?' => [14, 17, 1, 2, 4, 0, 4],
        b'!' => [4, 4, 4, 4, 4, 0, 4],
        b':' => [0, 12, 12, 0, 12, 12, 0],
        b'/' => [1, 1, 2, 4, 8, 16, 16],
        b'[' => [14, 8, 8, 8, 8, 8, 14],
        b']' => [14, 2, 2, 2, 2, 2, 14],
        b'*' => [0, 4, 21, 14, 21, 4, 0],
        _ => return None,
    };
    let mut out = [0; 8];
    for (y, bits) in rows.iter().enumerate() {
        out[y] = bits << 3;
    }
    Some(out)
}

/// One listener. `x` and `y` are the top left of the 16x32 figure; `flip`
/// mirrors it so the right group faces the stage; poses are idle, bob, clap
/// and cheer, each a top and bottom 16x16 OBJ name. OAM order is list order,
/// so the front row comes first and covers the back row.
#[derive(Clone, Copy, Debug)]
pub(super) struct Person {
    pub x: i32,
    pub y: i32,
    pub palette: u8,
    pub flip: bool,
    pub kid: bool,
    pub poses: [[u16; 2]; 4],
}
/// OBJ tiles in VRAM order, 16 tiles per row; 16x16 OBJ n uses n, n+1, n+16, n+17.
pub(super) struct Crowd {
    pub tiles: Vec<[u8; 32]>,
    pub palettes: [[[u16; 3]; 16]; 8],
    pub people: Vec<Person>,
}

// OBJ color roles, shared by every palette.
const OUTLINE: u8 = 1;
const SKIN_DARK: u8 = 2;
const SKIN: u8 = 3;
const SKIN_LIT: u8 = 4;
const HAIR: u8 = 5;
const HAIR_LIT: u8 = 6;
const CLOTH_DARK: u8 = 7;
const CLOTH: u8 = 8;
const CLOTH_LIT: u8 = 9;
const RIM: u8 = 14;

const ADULT: [&str; 32] = [
    "................",
    "................",
    "......oooo......",
    ".....ohhhhoo....",
    "....ohhhhhhHo...",
    "....ohhhhhhhHo..",
    "....ohhhsSSSHo..",
    "....ohhsSeSSeLo.",
    "....ohhsSSSSSLo.",
    ".....ohsSSSSLo..",
    ".....oosSSmmo...",
    "......ooSSSo....",
    ".......osSLo....",
    ".....oocCCRoo...",
    "....ocCCCCCCRo..",
    "....ocCCCCCCRo..",
    "....ocCCCCCCRo..",
    "....ocCCCCCCRo..",
    "....ocCCCCCCRo..",
    "....ocCCCCCCRo..",
    "....occCCCCCRo..",
    "....oppPPPPPPo..",
    "....opPPPPPPwo..",
    "....opPPPoPPwo..",
    "....opPPo.oPwo..",
    "....opPPo.oPwo..",
    "....opPPo.oPwo..",
    "....opPPo.oPwo..",
    "....opPPo.oPwo..",
    "...obbbbo.obbbo.",
    "...obbbbo.obbbbo",
    "...ooooo..ooooo.",
];
const KID: [&str; 32] = [
    "................",
    "................",
    "................",
    "................",
    "................",
    "................",
    "......oooo......",
    ".....ohhhhoo....",
    "....ohhhhhhHo...",
    "....ohhsSSSHo...",
    "....ohsSeSSeLo..",
    "....ohsSSSSSLo..",
    ".....osSSSmLo...",
    "......ooSSSo....",
    "......ocCCRo....",
    ".....ocCCCCRo...",
    ".....ocCCCCRo...",
    ".....ocCCCCRo...",
    ".....occCCCRo...",
    "....oppPPPPPPo..",
    "...opPPPPPPPPwo.",
    "...obbPPPPPPbbo.",
    "....oooooooooo..",
    "................",
    "................",
    "................",
    "................",
    "................",
    "................",
    "................",
    "................",
    "................",
];

type Figure = [[u8; 16]; 32];

fn parse(rows: &[&str; 32]) -> Figure {
    let mut out = [[0; 16]; 32];
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            out[y][x] = match ch {
                b'o' => OUTLINE,
                b's' => SKIN_DARK,
                b'S' => SKIN,
                b'L' => SKIN_LIT,
                b'h' => HAIR,
                b'H' => HAIR_LIT,
                b'c' => CLOTH_DARK,
                b'C' => CLOTH,
                b'R' => CLOTH_LIT,
                b'p' => 10,
                b'P' => 11,
                b'e' => 12,
                b'm' => 13,
                b'w' => RIM,
                b'b' => 15,
                _ => 0,
            };
        }
    }
    out
}

fn put(f: &mut Figure, x: i32, y: i32, c: u8) {
    if (0..16).contains(&x) && (0..32).contains(&y) {
        f[y as usize][x as usize] = c;
    }
}

/// Hairstyles: 0 short, 1 long, 2 curly top, 3 cap.
fn hair(f: &mut Figure, style: u8, top: i32) {
    match style {
        1 => {
            for y in top + 3..top + 11 {
                put(f, 3, y, OUTLINE);
                put(f, 4, y, HAIR);
                put(f, 5, y, if y % 3 == 0 { HAIR_LIT } else { HAIR });
            }
            put(f, 4, top + 11, OUTLINE);
            put(f, 5, top + 11, OUTLINE);
        }
        2 => {
            for (x, y) in [(5, 0), (6, -1), (7, -1), (8, -1), (9, -1), (10, 0), (11, 1)] {
                put(f, x, top + y, OUTLINE);
            }
            for (x, y) in [(6, 0), (7, 0), (9, 0), (5, 1), (11, 2)] {
                put(f, x, top + y, HAIR);
            }
            for (x, y) in [(8, 0), (10, 1)] {
                put(f, x, top + y, HAIR_LIT);
            }
        }
        3 => {
            for x in 5..12 {
                put(f, x, top + 1, CLOTH_DARK);
                put(f, x, top + 2, CLOTH);
            }
            for x in 9..15 {
                put(f, x, top + 3, CLOTH_DARK);
            }
            put(f, 15, top + 3, OUTLINE);
            put(f, 12, top + 2, CLOTH_LIT);
            put(f, 12, top + 1, OUTLINE);
        }
        _ => {}
    }
}

/// Pose 0 idle, 1 bob, 2 clap, 3 cheer.
fn figure(kid: bool, style: u8, pose: usize) -> Figure {
    let mut f = parse(if kid { &KID } else { &ADULT });
    let top = if kid { 6 } else { 2 };
    hair(&mut f, style, top);
    // Shoulder row, back arm column, front arm column, arm length.
    let (sh, back, front, len) = if kid { (15, 4, 12, 4) } else { (14, 3, 13, 7) };
    match pose {
        2 => {
            // Hands meet in front of the chest toward the stage.
            for y in sh..sh + 3 {
                put(&mut f, front, y, CLOTH);
                put(&mut f, front + 1, y, OUTLINE);
            }
            for (x, y, c) in [
                (front - 1, sh + 3, SKIN),
                (front, sh + 3, SKIN_LIT),
                (front + 1, sh + 3, SKIN_LIT),
                (front - 1, sh + 2, SKIN_DARK),
                (front + 2, sh + 3, OUTLINE),
                (front + 1, sh + 2, SKIN),
                (front + 2, sh + 2, OUTLINE),
                (front - 1, sh + 4, OUTLINE),
                (front, sh + 4, OUTLINE),
                (front + 1, sh + 4, OUTLINE),
            ] {
                put(&mut f, x, y, c);
            }
        }
        3 => {
            // Both arms raised beside the head, mouth wide.
            let reach = if kid { 6 } else { 9 };
            for i in 0..reach {
                let y = sh - i;
                let bx = back - i / 4;
                let fx = front + i / 4;
                put(&mut f, bx - 1, y, OUTLINE);
                put(&mut f, bx, y, CLOTH_DARK);
                put(&mut f, bx + 1, y, OUTLINE);
                put(&mut f, fx - 1, y, OUTLINE);
                put(&mut f, fx, y, CLOTH_LIT);
                put(&mut f, fx + 1, y, OUTLINE);
            }
            let bx = back - (reach - 1) / 4;
            let fx = front + (reach - 1) / 4;
            for (x, c) in [(bx, SKIN_DARK), (fx, SKIN_LIT)] {
                put(&mut f, x, sh - reach, c);
                put(&mut f, x, sh - reach - 1, c);
                put(&mut f, x - 1, sh - reach - 1, OUTLINE);
                put(&mut f, x + 1, sh - reach - 1, OUTLINE);
                put(&mut f, x, sh - reach - 2, OUTLINE);
            }
            let mouth = if kid { 12 } else { 10 };
            put(&mut f, 10, top + mouth - 2, 13);
            put(&mut f, 11, top + mouth - 2, 13);
            put(&mut f, 10, top + mouth - 1, 13);
        }
        _ => {
            // Arms at the sides.
            for y in sh..sh + len {
                put(&mut f, back - 1, y, OUTLINE);
                put(&mut f, back, y, CLOTH_DARK);
                put(&mut f, front, y, CLOTH_LIT);
                put(&mut f, front + 1, y, RIM);
                put(&mut f, front + 2, y, OUTLINE);
            }
            put(&mut f, back, sh + len, SKIN_DARK);
            put(&mut f, front, sh + len, SKIN);
            put(&mut f, front + 1, sh + len, SKIN_LIT);
            put(&mut f, back, sh + len + 1, OUTLINE);
            put(&mut f, front, sh + len + 1, OUTLINE);
            put(&mut f, front + 1, sh + len + 1, OUTLINE);
            put(&mut f, front + 2, sh + len, OUTLINE);
            put(&mut f, back - 1, sh + len, OUTLINE);
        }
    }
    if pose == 1 {
        // A small knee dip: everything above the knees drops one pixel.
        let knee = if kid { 20 } else { 24 };
        for y in (1..=knee).rev() {
            f[y] = f[y - 1];
        }
        f[0] = [0; 16];
    }
    f
}

fn tile4(f: &Figure, ox: usize, oy: usize) -> [u8; 32] {
    let mut tile = [0u8; 32];
    for y in 0..8 {
        for x in 0..8 {
            let color = f[oy + y][ox + x];
            for plane in 0..4 {
                tile[(plane / 2) * 16 + y * 2 + plane % 2] |= ((color >> plane) & 1) << (7 - x);
            }
        }
    }
    tile
}

/// Skin, hair and cloth ramps per palette; the outline is a dark plum.
type Look = ([u16; 3], [u16; 3], [u16; 3], [u16; 3]);
const LOOKS: [Look; 8] = [
    ([28, 21, 16], [9, 6, 4], [24, 8, 7], [7, 9, 16]),
    ([22, 14, 9], [4, 3, 4], [8, 16, 20], [12, 10, 8]),
    ([16, 10, 6], [4, 3, 4], [26, 20, 6], [6, 8, 14]),
    ([27, 19, 14], [22, 12, 5], [9, 18, 10], [14, 12, 10]),
    ([12, 7, 5], [3, 3, 4], [22, 11, 20], [8, 8, 12]),
    ([25, 17, 12], [14, 9, 5], [28, 14, 8], [6, 10, 10]),
    ([19, 12, 8], [6, 4, 4], [14, 12, 24], [16, 12, 8]),
    ([29, 23, 18], [26, 22, 12], [22, 22, 20], [9, 7, 12]),
];

fn shade(c: [u16; 3], num: u16, den: u16) -> [u16; 3] {
    c.map(|v| (v * num / den).clamp(3, 31))
}

fn palettes() -> [[[u16; 3]; 16]; 8] {
    LOOKS.map(|(skin, hair, cloth, pants)| {
        let warm = |c: [u16; 3]| [(c[0] + 4).min(31), (c[1] + 3).min(31), (c[2] + 1).min(31)];
        let hair_lit = [
            (hair[0] + 6).min(31),
            (hair[1] + 4).min(31),
            (hair[2] + 2).min(31),
        ];
        [
            [5, 3, 8],
            [5, 3, 8],
            shade(skin, 3, 4),
            skin,
            warm(skin),
            hair.map(|v| v.max(3)),
            hair_lit,
            shade(cloth, 2, 3),
            cloth,
            warm(cloth),
            shade(pants, 2, 3),
            pants,
            [4, 3, 6],
            [20, 7, 8],
            [30, 25, 15],
            [11, 7, 7],
        ]
    })
}

pub(super) fn crowd() -> Crowd {
    let mut tiles = vec![[0u8; 32]; 256];
    let mut used =
        std::collections::BTreeMap::<([u8; 32], [u8; 32], [u8; 32], [u8; 32]), u16>::new();
    let mut next = 0u16;
    let mut obj = |f: &Figure, oy: usize, tiles: &mut Vec<[u8; 32]>| -> u16 {
        let quad = (
            tile4(f, 0, oy),
            tile4(f, 8, oy),
            tile4(f, 0, oy + 8),
            tile4(f, 8, oy + 8),
        );
        if let Some(&n) = used.get(&quad) {
            return n;
        }
        let n = (next / 8) * 32 + (next % 8) * 2;
        next += 1;
        tiles[n as usize] = quad.0;
        tiles[n as usize + 1] = quad.1;
        tiles[n as usize + 16] = quad.2;
        tiles[n as usize + 17] = quad.3;
        used.insert(quad, n);
        n
    };
    let mut kinds = std::collections::BTreeMap::new();
    // (x, y, palette, flip, kid, hairstyle), front row first.
    let cast: [(i32, i32, u8, bool, bool, u8); 12] = [
        (98, 114, 3, false, true, 2),
        (150, 114, 7, true, true, 1),
        (24, 104, 0, false, false, 1),
        (50, 106, 4, false, false, 2),
        (196, 106, 5, true, false, 3),
        (222, 104, 2, true, false, 0),
        (6, 86, 1, false, false, 0),
        (32, 84, 6, false, false, 3),
        (58, 88, 2, false, false, 1),
        (184, 88, 7, true, false, 2),
        (210, 84, 3, true, false, 1),
        (236, 86, 6, true, false, 0),
    ];
    let mut people = Vec::new();
    for (x, y, palette, flip, kid, style) in cast {
        let poses = *kinds.entry((kid, style)).or_insert_with(|| {
            let mut poses = [[0u16; 2]; 4];
            for (pose, slot) in poses.iter_mut().enumerate() {
                let f = figure(kid, style, pose);
                *slot = [obj(&f, 0, &mut tiles), obj(&f, 16, &mut tiles)];
            }
            poses
        });
        people.push(Person {
            x,
            y,
            palette,
            flip,
            kid,
            poses,
        });
    }
    let last = tiles
        .iter()
        .rposition(|t| *t != [0; 32])
        .map_or(0, |i| i + 1);
    tiles.truncate(last.div_ceil(16) * 16);
    Crowd {
        tiles,
        palettes: palettes(),
        people,
    }
}

#[cfg(test)]
fn obj_pixel(tiles: &[[u8; 32]], name: u16, x: usize, y: usize) -> u8 {
    let n = name as usize + (y / 8) * 16 + x / 8;
    let Some(tile) = tiles.get(n) else { return 0 };
    let (tx, ty) = (x % 8, y % 8);
    (0..4).fold(0, |c, plane| {
        c | (((tile[(plane / 2) * 16 + ty * 2 + plane % 2] >> (7 - tx)) & 1) << plane)
    })
}

#[cfg(test)]
fn rgb(c: [u16; 3]) -> [u8; 3] {
    c.map(|v| ((v << 3) | (v >> 2)) as u8)
}

/// Composite the yard and the crowd, with `pose(person)` choosing each pose.
#[cfg(test)]
pub(super) fn preview(yard: &Canvas, crowd: &Crowd, pose: impl Fn(usize) -> usize) -> Vec<[u8; 3]> {
    let mut out: Vec<[u8; 3]> = yard.0.iter().map(|&i| rgb(YARD_RGB[i as usize])).collect();
    for (index, person) in crowd.people.iter().enumerate().rev() {
        let names = person.poses[pose(index) % 4];
        for (half, name) in names.iter().enumerate() {
            for y in 0..16 {
                for x in 0..16 {
                    let sx = if person.flip { 15 - x } else { x };
                    let c = obj_pixel(&crowd.tiles, *name, sx, y);
                    let px = person.x + x as i32;
                    let py = person.y + half as i32 * 16 + y as i32;
                    if c != 0 && (0..WIDTH as i32).contains(&px) && (0..HEIGHT as i32).contains(&py)
                    {
                        out[py as usize * WIDTH + px as usize] =
                            rgb(crowd.palettes[person.palette as usize][c as usize]);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn tiles_of(
        canvas: &Canvas,
        ids: &mut BTreeMap<[u8; 32], u16>,
        bytes: &mut Vec<u8>,
    ) -> Vec<u16> {
        let mut map = Vec::new();
        for ty in 0..HEIGHT / 8 {
            for tx in 0..WIDTH / 8 {
                map.push(crate::scene_tiles::tile_id(
                    ids,
                    bytes,
                    |x, y| canvas.0[y * WIDTH + x],
                    tx,
                    ty,
                ));
            }
        }
        map
    }

    #[test]
    fn hand_patches_stay_small() {
        for room in [studio, yard] {
            for guitar in Guitar::ALL {
                let mut ids = BTreeMap::new();
                let mut bytes = Vec::new();
                let rest = tiles_of(&room(false, guitar, false), &mut ids, &mut bytes);
                let pluck = tiles_of(&room(true, guitar, false), &mut ids, &mut bytes);
                let sing = tiles_of(&room(false, guitar, true), &mut ids, &mut bytes);
                let both = tiles_of(&room(true, guitar, true), &mut ids, &mut bytes);
                let hand: Vec<usize> = (0..rest.len()).filter(|&i| rest[i] != pluck[i]).collect();
                let mouth: Vec<usize> = (0..rest.len()).filter(|&i| rest[i] != sing[i]).collect();
                assert!((1..=16).contains(&hand.len()), "hand tiles {}", hand.len());
                assert!((1..=4).contains(&mouth.len()), "mouth tiles {}", mouth.len());
                // The two patches never share a tile, so either can be
                // written without the other.
                assert!(hand.iter().all(|i| !mouth.contains(i)));
                for i in 0..rest.len() {
                    let want = if hand.contains(&i) { pluck[i] } else if mouth.contains(&i) { sing[i] } else { rest[i] };
                    assert_eq!(both[i], want, "tile {i}");
                }
            }
        }
    }

    pub(super) fn bg_tile_count() -> usize {
        let mut ids = BTreeMap::new();
        let mut bytes = Vec::new();
        crate::scene_tiles::tile_id(&mut ids, &mut bytes, |_, _| 0, 0, 0);
        for pluck in [false, true] {
            for guitar in Guitar::ALL {
                for sing in [false, true] {
                    tiles_of(&studio(pluck, guitar, sing), &mut ids, &mut bytes);
                    tiles_of(&yard(pluck, guitar, sing), &mut ids, &mut bytes);
                }
            }
        }
        let mut count = ids.len();
        for c in 0..=255u8 {
            if let Some(rows) = glyph(c) {
                let mut tile = [0u8; 32];
                for (y, bits) in rows.iter().enumerate() {
                    tile[y * 2] = *bits;
                }
                if ids.insert(tile, 0).is_none() {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn studio_lighting_survives_every_performance_pose() {
        // Compare native 5-bit components before any display scaling.
        for guitar in Guitar::ALL {
            for pluck in [false, true] {
                for sing in [false, true] {
                    let frame = studio(pluck, guitar, sing);
                    let sample = |x, y| STUDIO_RGB[usize::from(frame.get(x, y))];
                    let sky = sample(24, 31);
                    let light = sample(38, 88);
                    assert!(sky[2] > sky[0] && light[0] > light[2]);
                    assert!(light[0] > sample(74, 88)[0]);
                    assert!(sample(129, 77)[0] >= sample(115, 70)[0] + 8);
                    assert!(sample(48, 95)[1] > light[1]);
                }
            }
        }
    }

    #[test]
    fn bg_tiles_fit_the_budget() {
        let count = bg_tile_count();
        assert!(count < 900, "bg tiles {count}");
        // Also exercise the actual packer, including the cassette and font.
        let packed = crate::measure::tiles().unwrap().tiles.len();
        assert_eq!(crate::measure::vram_bytes().unwrap(), 2048 + (packed as u32 + 160) * 32);
        assert!(packed < 900, "packed background tiles {packed}");
    }

    #[test]
    fn crowd_fits_obj_budgets() {
        let crowd = crowd();
        assert!(crowd.tiles.len() <= 256 && crowd.tiles.len().is_multiple_of(16));
        assert!((10..=12).contains(&crowd.people.len()));
        assert!(crowd.people.len() * 2 <= 24);
        assert!(crowd.people.iter().filter(|p| p.kid).count() >= 1);
        assert!(crowd.people.iter().any(|p| p.flip) && crowd.people.iter().any(|p| !p.flip));
        for p in &crowd.people {
            for names in p.poses {
                for name in names {
                    assert!(
                        name as usize + 17 < crowd.tiles.len()
                            && name % 2 == 0
                            && (name / 16) % 2 == 0
                    );
                }
            }
        }
        let mut max = 0;
        for line in 0..224 {
            let slivers: usize = crowd
                .people
                .iter()
                .map(|p| {
                    if (p.y..p.y + 32).contains(&line) {
                        2
                    } else {
                        0
                    }
                })
                .sum();
            max = max.max(slivers);
        }
        assert!(max <= 28, "slivers {max}");
    }

    #[test]
    fn every_person_shows_a_face() {
        let crowd = crowd();
        for (i, p) in crowd.people.iter().enumerate() {
            let mut skin = 0;
            let mut eyes = 0;
            for name in p.poses[0] {
                for y in 0..16 {
                    for x in 0..16 {
                        match obj_pixel(&crowd.tiles, name, x, y) {
                            2..=4 => skin += 1,
                            12 => eyes += 1,
                            _ => {}
                        }
                    }
                }
            }
            assert!(skin >= 8 && eyes >= 1, "person {i} skin {skin} eyes {eyes}");
            for pose in 1..4 {
                assert_ne!(p.poses[pose], p.poses[0], "person {i} pose {pose}");
            }
        }
    }

    #[test]
    fn palettes_are_lit_not_black() {
        for room in [STUDIO_RGB, YARD_RGB] {
            let panel = room[0];
            assert!(panel[2] >= panel[0] + 2 && panel[2] >= 6, "panel {panel:?}");
        }
        let crowd = crowd();
        for table in std::iter::once(&STUDIO_RGB)
            .chain(std::iter::once(&YARD_RGB))
            .chain(crowd.palettes.iter())
        {
            for c in table {
                assert!(
                    c[0] >= 2 && c[1] >= 2 && c[2] >= 3 && c.iter().all(|&v| v <= 31),
                    "{c:?}"
                );
            }
        }
        let skins: std::collections::BTreeSet<_> = crowd.palettes.iter().map(|p| p[3]).collect();
        assert!(skins.len() >= 6);
    }

    #[test]
    fn glyphs_cover_the_text() {
        for c in b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#m.,'-?!:/[]*".iter() {
            let rows = glyph(*c).unwrap_or_else(|| panic!("glyph {}", *c as char));
            assert!(rows.iter().any(|&r| r != 0), "blank {}", *c as char);
            assert!(rows.iter().all(|&r| r & 0x07 == 0));
        }
        assert_eq!(glyph(b' '), Some([0; 8]));
        assert_eq!(glyph(b'~'), None);
    }

    #[test]
    #[ignore]
    fn write_previews() {
        let Ok(dir) = std::env::var("MEASURE_ART_PREVIEW") else {
            return;
        };
        let save = |name: &str, rgb: Vec<[u8; 3]>| {
            let image = crate::emu::RgbImage {
                width: WIDTH as u32,
                height: HEIGHT as u32,
                rgb,
            };
            std::fs::write(
                format!("{dir}/{name}.png"),
                crate::emu::encode_png(&image).unwrap(),
            )
            .unwrap();
        };
        let paint = |canvas: &Canvas, table: &[[u16; 3]; 16]| {
            canvas.0.iter().map(|&i| rgb(table[i as usize])).collect()
        };
        for (g, name) in Guitar::ALL.into_iter().zip(["acoustic", "clean", "driven"]) {
            save(&format!("studio_{name}"), paint(&studio(false, g, false), &STUDIO_RGB));
            save(&format!("studio_{name}_pluck"), paint(&studio(true, g, false), &STUDIO_RGB));
            save(&format!("yard_{name}"), paint(&yard(false, g, false), &YARD_RGB));
            save(&format!("yard_{name}_sing"), paint(&yard(true, g, true), &YARD_RGB));
        }
        let crowd = crowd();
        for (pose, name) in ["idle", "bob", "clap", "cheer"].iter().enumerate() {
            save(
                &format!("yard_{name}"),
                preview(&yard(pose % 2 == 1, Guitar::Acoustic, pose == 2), &crowd, |_| pose),
            );
        }
        save("yard_mixed", preview(&yard(true, Guitar::Driven, true), &crowd, |i| i % 4));
        eprintln!("bg tiles {}", bg_tile_count());
        eprintln!("obj tiles {}", crowd.tiles.len());
    }
}
