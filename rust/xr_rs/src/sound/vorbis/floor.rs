//! The rough shape of the spectrum, as lines between a few points (`floor1.c`).
//!
//! The other kind, floor 0, is only in files made before Vorbis 1.0. Those stay with the C.

use super::bits::{bits_of, Bits};
use super::book::Book;
use super::synth::DECIBELS;
use super::{Fault, Odd};

#[derive(Debug, Default)]
struct Class {
    dim: usize,
    sub_bits: u32,
    book: usize,
    sub_books: [Option<usize>; 8],
}

/// `vorbis_info_floor1` and `vorbis_look_floor1`
#[derive(Debug)]
pub struct Floor {
    /// The class of each group of points.
    groups: Vec<usize>,
    classes: Vec<Class>,
    multiplier: i32,
    /// Where the points are, in the order of the file.
    posts: Vec<i32>,
    /// The points from left to right.
    order: Vec<usize>,
    /// The closest points on both sides among those that come earlier in the file.
    neighbors: Vec<(usize, usize)>,
}

/// Most points after the first two (`VIF_POSIT`).
const MOST_POSTS: usize = 63;

/// The heights of one packet.
pub type Fit = [i32; MOST_POSTS + 2];

/// Marks a point that is on the line between its neighbors.
const UNUSED: i32 = 0x8000;

impl Floor {
    /// `floor1_unpack` and `floor1_look`
    pub fn read(bits: &mut Bits, books: usize) -> Result<Floor, Fault> {
        // At the end of the data the C has -1 groups here, and fails further down.
        let count = bits.number(5).ok_or(Fault::Bad)?;
        let groups = (0..count).map(|_| bits.number(4)).collect::<Option<Vec<_>>>().ok_or(Fault::Bad)?;
        let mut classes = Vec::new();
        for _ in 0..groups.iter().max().map_or(0, |m| m + 1) {
            let mut class = Class { dim: bits.number(3).ok_or(Fault::Bad)? + 1, ..Default::default() };
            class.sub_bits = bits.number(2).ok_or(Fault::Bad)? as u32;
            if class.sub_bits != 0 {
                class.book = bits.number(8).ok_or(Fault::Bad)?;
            }
            if class.book >= books {
                return Err(Fault::Bad);
            }
            for book in &mut class.sub_books[..1 << class.sub_bits] {
                *book = bits.number(8).ok_or(Fault::Bad)?.checked_sub(1);
                if book.is_some_and(|b| b >= books) {
                    return Err(Fault::Bad);
                }
            }
            classes.push(class);
        }
        let multiplier = bits.number(2).ok_or(Fault::Bad)? as i32 + 1;
        let range = bits.number(4).ok_or(Fault::Bad)? as u32;
        let count = groups.iter().map(|&g| classes[g].dim).sum::<usize>();
        if count > MOST_POSTS {
            return Err(Fault::Unknown(Odd::Headers));
        }
        let mut posts = vec![0, 1 << range];
        for _ in 0..count {
            posts.push(bits.number(range).ok_or(Fault::Bad)? as i32);
        }
        let mut order: Vec<usize> = (0..posts.len()).collect();
        order.sort_unstable_by_key(|&i| posts[i]);
        if order.windows(2).any(|w| posts[w[0]] == posts[w[1]]) {
            return Err(Fault::Bad);
        }
        let neighbors = (2..posts.len())
            .map(|i| {
                let (mut low, mut high) = (0, 1);
                for j in 0..i {
                    if posts[j] > posts[low] && posts[j] < posts[i] {
                        low = j;
                    }
                    if posts[j] < posts[high] && posts[j] > posts[i] {
                        high = j;
                    }
                }
                (low, high)
            })
            .collect();
        Ok(Floor { groups, classes, multiplier, posts, order, neighbors })
    }

    /// `floor1_inverse1`: the heights for one packet and channel. `None` if the channel is silent.
    pub fn heights(&self, bits: &mut Bits, books: &[Book]) -> Option<Fit> {
        if bits.read(1) != 1 {
            return None;
        }
        let range = [256, 128, 86, 64][self.multiplier as usize - 1];
        let mut fit = [0; MOST_POSTS + 2];
        let first_bits = bits_of(range as u32 - 1);
        fit[0] = bits.read(first_bits);
        fit[1] = bits.read(first_bits);
        let mut at = 2;
        for &group in &self.groups {
            let class = &self.classes[group];
            let mut which = 0;
            if class.sub_bits != 0 {
                which = books[class.book].entry(bits)?;
            }
            for value in &mut fit[at..at + class.dim] {
                if let Some(book) = class.sub_books[which & ((1 << class.sub_bits) - 1)] {
                    *value = books[book].entry(bits)? as i32;
                }
                which >>= class.sub_bits;
            }
            at += class.dim;
        }

        for (i, &(low, high)) in (2..).zip(&self.neighbors) {
            let predicted = between(self.posts[low], self.posts[high], fit[low], fit[high], self.posts[i]);
            let value = fit[i];
            if value == 0 {
                fit[i] = predicted | UNUSED;
                continue;
            }
            let (above, below) = (range - predicted, predicted);
            let room = above.min(below) << 1;
            fit[i] = predicted
                + if value >= room {
                    if above > below {
                        value - below
                    } else {
                        -1 - (value - above)
                    }
                } else if value & 1 != 0 {
                    -((value + 1) >> 1)
                } else {
                    value >> 1
                };
            fit[low] &= 0x7fff;
            fit[high] &= 0x7fff;
        }
        Some(fit)
    }

    /// `floor1_inverse2`: multiplies the spectrum with the lines between the heights.
    ///
    /// A damaged packet can have heights outside the table, where the C reads other memory. Here
    /// they end at the ends of the table.
    pub fn apply(&self, fit: Option<&Fit>, spectrum: &mut [f32]) {
        let Some(fit) = fit else {
            spectrum.fill(0.0);
            return;
        };
        let height = |v: i32| (v * self.multiplier).clamp(0, 255);
        let mut x = 0;
        let mut y = height(fit[0]);
        for &i in &self.order[1..] {
            if fit[i] & 0x7fff == fit[i] {
                let next = (self.posts[i], height(fit[i]));
                line((x, y), next, spectrum);
                (x, y) = next;
            }
        }
        if let Some(rest) = spectrum.get_mut(x as usize..) {
            rest.iter_mut().for_each(|v| *v *= DECIBELS[y as usize]);
        }
    }
}

/// `render_point`
fn between(x0: i32, x1: i32, y0: i32, y1: i32, x: i32) -> i32 {
    let y0 = y0 & 0x7fff;
    let dy = (y1 & 0x7fff) - y0;
    let off = dy.abs() * (x - x0) / (x1 - x0);
    if dy < 0 {
        y0 - off
    } else {
        y0 + off
    }
}

/// `render_line`: from the first point up to the one before the last.
fn line((x0, y0): (i32, i32), (x1, y1): (i32, i32), spectrum: &mut [f32]) {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let base = dy / dx;
    let step = base + if dy < 0 { -1 } else { 1 };
    let rest = dy.abs() - (base * dx).abs();
    let end = spectrum.len().min(x1 as usize);
    let Some(part) = spectrum.get_mut(x0 as usize..end) else { return };
    let (mut y, mut error) = (y0, 0);
    for v in part {
        *v *= DECIBELS[(y & 255) as usize];
        error += rest;
        if error >= dx {
            error -= dx;
            y += step;
        } else {
            y += base;
        }
    }
}
