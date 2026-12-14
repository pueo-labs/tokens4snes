//! Both rooms share the lamp, guitar, and player. Artwork is drawn at native size.
pub(super) const WIDTH: usize = 256;
pub(super) const HEIGHT: usize = 152;
pub(super) const RGB: [[u16; 3]; 16] = [
    [4, 3, 6],
    [7, 6, 10],
    [9, 9, 14],
    [11, 13, 17],
    [14, 17, 21],
    [17, 21, 23],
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
    fn studio(&mut self) {
        self.rect(0, 0, 256, 116, 8);
        for x in (0..256).step_by(16) {
            self.rect(x, 0, 1, 115, 7);
        }
        // Recessed sash, four panes, wet diagonal reflections.
        self.rect(12, 12, 69, 65, 6);
        self.rect(15, 15, 63, 59, 3);
        for x in [19, 28, 43, 54, 67] {
            self.line(x, 20, x - 3, 27, 4);
            self.line(x + 4, 44, x, 53, 5);
        }
        for (x, h) in [(17, 9), (25, 15), (32, 11), (40, 16), (54, 12), (68, 19)] {
            self.rect(x, 67 - h, 8, h, 2);
        }
        self.rect(44, 15, 3, 58, 7);
        self.rect(15, 42, 63, 3, 7);
        self.rect(9, 74, 75, 4, 9);
        self.rect(0, 116, 256, 36, 7);
        for y in [123, 137, 150] {
            self.rect(0, y, 256, 1, 8);
        }
        // A framed show print, a shelf of records and a paint-worn foot rail.
        self.rect(91, 21, 19, 29, 6);
        self.rect(93, 23, 15, 24, 10);
        self.rect(95, 25, 11, 12, 3);
        self.oval(101, 30, 3, 3, 11);
        self.line(95, 35, 105, 29, 5);
        self.rect(95, 40, 11, 1, 7);
        self.rect(95, 43, 6, 1, 7);
        self.rect(152, 46, 30, 3, 6);
        for (x, h, c) in [(155, 15, 13), (159, 12, 9), (164, 18, 3), (169, 14, 7)] {
            self.rect(x, 46 - h, 3, h, c);
            self.rect(x, 44 - h, 2, 1, 11);
        }
        self.rect(0, 113, 256, 3, 6);
        self.rect(0, 112, 256, 1, 9);
        // Work desk, open notebook and broad lamp shade.
        self.rect(13, 99, 78, 5, 6);
        self.rect(18, 104, 4, 30, 8);
        self.rect(82, 104, 4, 30, 8);
        self.rect(44, 95, 22, 3, 11);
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
                if row == 6 { 12 } else { 10 },
            );
        }
        // Two instrument silhouettes hang above a low grille amp.
        self.rect(190, 25, 52, 3, 6);
        for (x, y, body) in [(204, 62, 9), (226, 67, 13)] {
            self.line(x, y, x + 4, 28, 6);
            self.line(x + 1, y, x + 5, 28, 11);
            self.rect(x + 3, 24, 4, 9, 9);
            self.oval(x, y + 8, 7, 10, 6);
            self.oval(x + 1, y + 8, 5, 8, body);
            self.oval(x + 1, y + 9, 2, 2, 6);
        }
        self.rect(193, 92, 46, 34, 6);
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
        self.oval(207, 60, 3, 3, 9);
        self.oval(222, 66, 3, 5, 13);
        self.rect(202, 24, 2, 2, 11);
        self.rect(230, 30, 2, 2, 11);
        self.oval(185, 130, 11, 3, 1);
        self.oval(185, 129, 9, 2, 7);
        self.line(175, 130, 158, 119, 1);
        self.rect(90, 119, 81, 15, 13);
        for x in (92..168).step_by(6) {
            self.rect(x, 120, 1, 12, 8);
        }
    }
    fn yard(&mut self) {
        self.rect(0, 0, 256, 152, 3);
        self.rect(0, 45, 256, 42, 4);
        self.oval(202, 23, 10, 10, 11);
        self.oval(199, 20, 9, 9, 3);
        for (x, y) in [(61, 12), (104, 20), (156, 8), (176, 27), (232, 12)] {
            self.rect(x, y, 1, 1, 10);
        }
        // Rooflines, maples and a fence behind the family chairs.
        for (x, y, r) in [(8, 48, 25), (34, 56, 16), (228, 45, 23), (250, 48, 27)] {
            self.oval(x, y, r, r, 2);
            self.oval(x - 4, y + 3, r - 6, r - 8, 15);
            self.rect(x - 2, 56, 5, 30, 6);
        }
        // A porch two yards away, just visible beyond the fence.
        for y in 0..9 {
            self.rect(76 - y, 57 + y, 29 + y * 2, 1, 2);
        }
        self.rect(71, 66, 38, 8, 3);
        self.rect(80, 67, 6, 6, 10);
        self.rect(83, 67, 1, 6, 6);
        self.rect(96, 67, 6, 6, 7);
        self.rect(88, 53, 3, 8, 2);
        self.rect(0, 93, 256, 59, 15);
        for (x, y) in [
            (22, 109),
            (74, 100),
            (153, 141),
            (181, 115),
            (240, 137),
            (11, 143),
        ] {
            self.line(x, y, x - 2, y - 3, 2);
            self.line(x, y, x + 3, y - 2, 3);
        }
        for x in (0..256).step_by(9) {
            self.rect(x, 74, 8, 23, 7);
            self.rect(x + 1, 72, 6, 2, 8);
        }
        self.rect(0, 82, 256, 2, 9);
        self.rect(0, 94, 256, 4, 6);
        self.rect(85, 113, 90, 14, 8);
        self.rect(85, 125, 90, 2, 6);
        self.rect(85, 113, 90, 1, 10);
        for x in [99, 120, 141, 162] {
            self.rect(x, 115, 1, 10, 7);
        }
        for x in 0..256 {
            let y = 12 + (128 - (x - 128_i32).abs()) / 6;
            self.rect(x, y, 1, 1, 1);
            if x % 20 == 6 {
                self.rect(x, y + 1, 2, 3, 9);
                self.rect(x - 1, y + 4, 4, 4, 11);
                self.rect(x, y + 5, 2, 2, 12);
            }
        }
        for (x, y, c) in [(38, 123, 3), (66, 132, 8), (194, 130, 13), (222, 118, 3)] {
            self.rect(x - 12, y + 5, 4, 14, 6);
            self.rect(x + 9, y + 5, 4, 14, 6);
            self.oval(x, y, 10, 10, c);
            self.oval(x, y - 13, 6, 7, 7);
            self.oval(x - 1, y - 15, 6, 4, 6);
            self.rect(x - 12, y + 4, 25, 4, 9);
        }
    }
    fn guitarist(&mut self, pluck: bool) {
        // Brown trousers, chair, plain rust shirt, dark glasses and beard.
        self.rect(118, 110, 4, 19, 6);
        self.rect(144, 110, 4, 19, 6);
        self.rect(114, 107, 36, 4, 9);
        self.oval(129, 104, 14, 6, 7);
        self.rect(118, 106, 7, 17, 8);
        self.rect(137, 106, 7, 16, 8);
        self.rect(115, 122, 11, 4, 6);
        self.rect(138, 120, 12, 4, 6);
        self.oval(131, 85, 15, 18, 14);
        self.rect(127, 68, 7, 6, 9);
        self.oval(129, 61, 9, 11, 10);
        self.oval(127, 57, 6, 6, 11);
        self.rect(120, 60, 17, 3, 1);
        self.rect(122, 61, 3, 1, 4);
        self.rect(130, 61, 3, 1, 4);
        self.oval(131, 66, 6, 5, 13);
        self.rect(130, 64, 7, 2, 9);
        self.oval(123, 96, 11, 8, 6);
        self.oval(124, 95, 10, 7, 10);
        self.oval(131, 91, 6, 6, 10);
        self.line(128, 94, 154, 78, 6);
        self.line(128, 95, 155, 78, 11);
        self.rect(152, 76, 6, 4, 9);
        self.rect(123, 94, 4, 2, 6);
        self.rect(141, 81, 5, 4, 10);
        self.line(117, 83, 122, 89, 14);
        let hand_y = if pluck { 94 } else { 90 };
        self.line(122, 89, 126, hand_y, 11);
        self.rect(125, hand_y, 3, 2, 11);
    }
}
pub(super) fn scene(yard: bool, pluck: bool) -> Canvas {
    let mut canvas = Canvas(vec![0; WIDTH * HEIGHT]);
    if yard {
        canvas.yard();
    } else {
        canvas.studio();
    }
    canvas.guitarist(pluck);
    canvas
}
