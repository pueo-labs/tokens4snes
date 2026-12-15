//! Native-size pond, two shorelines and a sixteen-pixel pond turtle.
pub(super) const HEIGHT: usize = 152;
pub(super) const PALETTES: [[[u16; 3]; 16]; 2] = [
    [
        [3, 6, 7],
        [8, 11, 10],
        [10, 14, 12],
        [12, 17, 14],
        [15, 20, 15],
        [19, 23, 17],
        [24, 25, 18],
        [28, 26, 20],
        [8, 15, 16],
        [10, 19, 19],
        [13, 21, 20],
        [18, 23, 21],
        [20, 15, 10],
        [15, 11, 8],
        [27, 20, 13],
        [29, 28, 22],
    ],
    [
        [4, 6, 8],
        [9, 10, 11],
        [12, 13, 12],
        [15, 15, 12],
        [20, 17, 11],
        [23, 19, 12],
        [26, 22, 15],
        [29, 24, 17],
        [9, 14, 16],
        [12, 17, 18],
        [16, 19, 19],
        [21, 22, 19],
        [20, 13, 8],
        [14, 10, 9],
        [28, 17, 10],
        [30, 27, 21],
    ],
];
pub(super) fn shore(x: usize, route: usize) -> usize {
    let distance = x.saturating_sub(30).min(226usize.saturating_sub(x));
    let reach = distance.min(65);
    let shape = reach * (130 - reach);
    let bank = if route == 0 { 34 } else { 25 };
    let hollow = (x as i32 - if route == 0 { 126 } else { 152 }).unsigned_abs() as usize;
    let bend = 7usize.saturating_sub(hollow / 4);
    if route == 0 {
        102 + bend - shape * bank / 4225
    } else {
        102 + shape * bank / 4225 + bend
    }
}
struct Canvas(Vec<u8>);
impl Canvas {
    fn p(&mut self, x: i32, y: i32, c: u8) {
        if (0..256).contains(&x) && (0..HEIGHT as i32).contains(&y) {
            self.0[y as usize * 256 + x as usize] = c;
        }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u8) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.p(xx, yy, c);
            }
        }
    }
    fn oval(&mut self, x: i32, y: i32, w: i32, h: i32, c: u8) {
        for dy in -h..=h {
            for dx in -w..=w {
                if dx * dx * h * h + dy * dy * w * w <= w * w * h * h {
                    self.p(x + dx, y + dy, c);
                }
            }
        }
    }
    fn line(&mut self, x: i32, y: i32, xx: i32, yy: i32, c: u8) {
        let d = (xx - x).abs().max((yy - y).abs()).max(1);
        for i in 0..=d {
            self.p(x + (xx - x) * i / d, y + (yy - y) * i / d, c);
        }
    }
}
pub(super) fn pond(autumn: bool) -> Vec<u8> {
    let mut a = Canvas(vec![7; 256 * HEIGHT]);
    // Thin dawn bands frame distant evergreens and their softer reflections.
    a.rect(0, 13, 256, 14, 6);
    a.rect(0, 27, 256, 21, 5);
    a.oval(186, 22, 10, 10, 15);
    for x in 0..256 {
        let hill = 28 + ((x / 4 + 9) % 31 - 15i32).abs() / 3 + ((x + 11) % 47 - 23).abs() / 5;
        a.rect(x, hill, 1, 54 - hill, 4);
    }
    for n in 0..31 {
        let x = (n * 47 + 11) % 268 - 6;
        let y = 37 + (n * 17) % 12;
        let h = 7 + (n * 19) % 14;
        for k in 0..h {
            let w = k / 3;
            a.rect(x - w, y - h + k, 2 * w + 1, 1, 3);
        }
    }
    a.rect(0, 49, 256, 8, 8);
    for x in 0..256 {
        let upper = shore(x, 0) as i32;
        let lower = shore(x, 1) as i32;
        a.rect(x as i32, 55, 1, upper - 55, 4);
        a.rect(x as i32, upper - 3, 1, 4, 6);
        a.rect(x as i32, upper + 1, 1, 2, 3);
        if lower > upper + 4 {
            a.rect(x as i32, upper + 3, 1, lower - upper - 4, 0);
        }
        a.rect(x as i32, lower - 1, 1, 4, 5);
        a.rect(x as i32, lower + 3, 1, 152 - lower, 3);
    }
    // Pencil-thin broken reflections beneath the sun. Dark submerged
    // stretches at the north edge give the shallows a bank of their own.
    for x in 34..222 {
        let y = shore(x, 0) as i32 + 3;
        if y + 3 < shore(x, 1) as i32 {
            a.rect(x as i32, y, 1, 1 + (x % 23 < 7) as i32, 8);
        }
    }
    for (x, y, w) in [
        (174, 82, 13),
        (169, 85, 20),
        (180, 88, 8),
        (163, 91, 12),
        (176, 95, 15),
        (171, 100, 7),
    ] {
        a.rect(x, y, w, 1, 11);
    }
    for (x, y, w) in [
        (12, 8, 24),
        (23, 10, 20),
        (99, 17, 14),
        (105, 16, 16),
        (193, 31, 17),
    ] {
        a.rect(x, y, w, 1, 7);
    }
    // Willows on the far bank; a drooping crown and long fine branches.
    for (x, y, r) in [(17, 79, 19), (227, 71, 16), (251, 77, 17)] {
        a.line(x, y, x - 2, y - 30, 13);
        a.line(x + 1, y, x - 1, y - 31, 12);
        for (dx, dy, w, h) in [(-8, -29, 10, 6), (1, -35, 12, 7), (10, -29, 11, 6)] {
            a.oval(x + dx, y + dy, w.min(r), h, 2);
            a.oval(x + dx - 1, y + dy - 2, w - 2, h - 2, 4);
        }
        for n in 0..17 {
            let dx = (n * 11) % 34 - 16;
            let len = (n * 7) % 15;
            a.line(
                x + dx,
                y - 28,
                x + dx - 2,
                y - 20 + len,
                if n % 3 == 0 { 5 } else { 3 },
            );
        }
    }
    // Separate strokes keep the sedge, clover and lily pads recognizable.
    for n in 0..158 {
        let x = (n * 67 + n * n * 3 + 9) % 256;
        let y = shore(x as usize, 1) as i32 + 6 + ((n * 31 + n * n / 5) % 19);
        a.line(x, y, x - 2, y - 3, 2);
        a.line(x, y, x + 2, y - 2, 4);
    }
    for (x, y) in [
        (66, 99),
        (82, 105),
        (76, 98),
        (178, 94),
        (188, 96),
        (147, 118),
    ] {
        a.oval(x, y, 6, 2, 3);
        a.rect(x - 3, y - 1, 6, 1, 5);
        a.rect(x + 2, y, 3, 1, 9);
    }
    for n in 0..12 {
        let x = 52 + n * 3;
        let y = shore(x as usize, 0) as i32 - 3;
        a.line(x, y, x + 1, y - 7 - (n % 4), 2);
        a.rect(x, y - 11 - (n % 4), 2, 4, 12);
    }
    for (x, y) in [(103, 136), (109, 137), (119, 138), (125, 135), (141, 138)] {
        if autumn {
            a.line(x, y, x + 2, y - 4, 12);
            a.oval(x + 3, y - 4, 3, 1, 14);
        } else {
            a.line(x, y, x, y - 4, 2);
            a.oval(x - 2, y - 4, 2, 1, 5);
            a.oval(x + 1, y - 5, 2, 2, 6);
        }
    }
    // Foreground grasses and tall seedheads frame the water from the banks.
    for (base, flip) in [(4, 1), (251, -1), (23, 1)] {
        for (dx, h) in [(1, 19), (4, 13), (8, 24), (12, 10), (15, 15)] {
            let x = base + dx * flip;
            let y = 145 + (dx % 5);
            a.line(x, y, x - 3 * flip, y - h, 1);
            a.line(x, y - 1, x + 4 * flip, y - 7, 2);
            if h > 17 {
                a.rect(x - 4 * flip, y - h - 3, 2, 5, 12);
            }
        }
    }
    // East landing: one half-submerged trunk and a pale broken branch.
    a.line(208, 103, 249, 94, 13);
    a.line(209, 104, 250, 95, 12);
    a.line(220, 100, 217, 94, 13);
    a.line(217, 94, 211, 92, 12);
    if autumn {
        for (x, y) in [(153, 88), (165, 100), (98, 113), (139, 95)] {
            a.oval(x, y, 3, 1, 14);
            a.p(x + 3, y - 1, 12);
        }
    } else {
        a.oval(81, 101, 2, 1, 15);
        a.p(81, 99, 7);
    }
    a.0
}
pub(super) const SHELL: [&[u8; 16]; 16] = [
    b"................",
    b"................",
    b"................",
    b".....22222......",
    b"...22455422.....",
    b"..2455544542....",
    b"..24522544522...",
    b".224452255442.22",
    b".254445545422445",
    b"2242224442224452",
    b".23322222223322.",
    b"..33333333332...",
    b"...22...22......",
    b"..22.....22.....",
    b"................",
    b"................",
];

// Kingfisher on the willow after a remembered return to the east log.
pub(super) const KINGFISHER: [&[u8; 16]; 16] = [
    b"................",
    b".......666......",
    b"......66666.....",
    b"......67722.....",
    b"......6777222...",
    b".....66777......",
    b"....666774......",
    b"...6666744......",
    b"..66666744......",
    b".66666744.......",
    b"....67744.......",
    b".....744........",
    b".....2.2........",
    b"....22.22.......",
    b"................",
    b"................",
];

pub(super) fn step() -> [&'static [u8; 16]; 16] {
    let mut pose = SHELL;
    pose[11] = b"..33333333332...";
    pose[12] = b"..22......22....";
    pose[13] = b"...22......22...";
    pose
}

// 8x8 visual pond clues (readable with sound muted), stored in spare sprite tiles 6 and 7.
pub(super) const BUBBLE_CLUE: [&[u8; 8]; 8] = [
    b"........",
    b"...55...",
    b"..5..5..",
    b"..5.5...",
    b"...55...",
    b".....6..",
    b"....66..",
    b"........",
];

pub(super) const FEATHER_CLUE: [&[u8; 8]; 8] = [
    b"........",
    b".....66.",
    b"....667.",
    b"...667..",
    b"..667...",
    b".674....",
    b".4......",
    b"........",
];
