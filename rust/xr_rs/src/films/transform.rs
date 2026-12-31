//! From the numbers of a block to its pixels, chapter 7.9 of the description

/// Cosines of 1/16 to 7/16 of a half turn, in 65536ths
const C: [i32; 8] = [0, 64277, 60547, 54491, 46341, 36410, 25080, 12785];

fn part(c: usize, x: i32) -> i32 {
    (C[c] * x) >> 16
}

/// For sums that have to fit 16 bits first
fn cut(x: i32) -> i32 {
    i32::from(x as i16)
}

#[inline(always)]
fn row(x: [i32; 8]) -> [i32; 8] {
    let (a, b) = (part(4, cut(x[0] + x[4])), part(4, cut(x[0] - x[4])));
    let (c, d) = (part(6, x[2]) - part(2, x[6]), part(2, x[2]) + part(6, x[6]));
    let (e, h) = (part(7, x[1]) - part(1, x[7]), part(1, x[1]) + part(7, x[7]));
    let (f, g) = (part(3, x[5]) - part(5, x[3]), part(5, x[5]) + part(3, x[3]));
    let (e, f) = (e + f, part(4, cut(e - f)));
    let (h, g) = (h + g, part(4, cut(h - g)));
    let (a, d) = (a + d, a - d);
    let (b, c) = (b + c, b - c);
    let (g, f) = (g + f, g - f);
    [a + h, b + g, c + f, d + e, d - e, c - f, b - g, a - h].map(cut)
}

/// `rows`: how many of the first rows and columns can have numbers that are not 0
pub fn back(block: &[i16; 64], rows: usize) -> [i16; 64] {
    // Sideways, then up and down. Between them the block is turned, so that both go along rows.
    let mut turned = [[0i32; 8]; 8];
    for y in 0..rows {
        let out = row(core::array::from_fn(|x| i32::from(block[y * 8 + x])));
        for x in 0..8 {
            turned[x][y] = out[x];
        }
    }
    let mut to = [0; 64];
    for (x, column) in turned.into_iter().enumerate() {
        let out = row(column);
        for y in 0..8 {
            to[y * 8 + x] = ((out[y] + 8) >> 4) as i16;
        }
    }
    to
}
