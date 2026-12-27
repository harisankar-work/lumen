//! A mouse wheel sends one large step a notch; a touchpad sends many small ones, and goes on for a
//! while after the fingers have left.
use std::time::{Duration, Instant};

/// Whole steps out of a stream of small ones.
#[derive(Default)]
pub struct Steps {
    sum: i32,
    last: Option<Instant>,
}
impl Steps {
    pub fn take(&mut self, by: i32, each: i32, now: Instant) -> i32 {
        if self.last.is_none_or(|t| now - t > Duration::from_millis(400)) || self.sum.signum() * by.signum() < 0 {
            self.sum = 0;
        }
        self.last = Some(now);
        self.sum += by;
        let n = self.sum / each;
        self.sum -= n * each;
        n
    }
}

/// One turn for each swipe, however hard it was.
#[derive(Default)]
pub struct Swipe {
    sum: i32,
    last: Option<Instant>,
    turned: Option<Instant>,
    /// How strong it is, evened out because single steps vary a lot, and the weakest it was since the
    /// turn. Much more than that again is a new swipe.
    level: f32,
    least: f32,
    before: i32,
}
impl Swipe {
    /// -1, 0 or 1: which way to turn.
    pub fn take(&mut self, by: i32, now: Instant) -> i32 {
        let since = |t: Option<Instant>| t.map_or(Duration::MAX, |t| now - t);
        if since(self.last) > Duration::from_millis(160) {
            (self.sum, self.turned, self.level) = (0, None, 0.0);
        }
        self.last = Some(now);
        let before = std::mem::replace(&mut self.before, by);
        self.level = self.level * 0.6 + by.abs() as f32 * 0.4;
        if self.turned.is_some() {
            let again = self.level > (self.least * 2.5).max(60.0) && since(self.turned) > Duration::from_millis(300);
            // The notches of a mouse wheel are all alike.
            let notch = by.abs() % 120 == 0 && before % 120 == 0 && since(self.turned) > Duration::from_millis(250);
            if !again && !notch {
                self.least = self.least.min(self.level);
                return 0;
            }
            (self.sum, self.turned) = (0, None);
        }
        if self.sum.signum() * by.signum() < 0 {
            self.sum = 0;
        }
        self.sum += by;
        if self.sum.abs() < 60 {
            return 0;
        }
        (self.turned, self.least) = (Some(now), self.level);
        self.sum.signum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(s: &mut Swipe, t: Instant, all: &[(i32, u64)]) -> i32 {
        all.iter().map(|(by, at)| s.take(*by, t + Duration::from_millis(*at))).sum()
    }
    #[test]
    fn one_turn_a_swipe() {
        let t = Instant::now();
        let mut s = Swipe::default();
        // As a touchpad sent it, with its long tail.
        let one = [(1834, 0), (115, 29), (132, 40), (79, 72), (58, 73), (53, 97), (57, 130), (31, 167), (4, 197)];
        assert_eq!(run(&mut s, t, &one), 1);
        // The next one, after a pause and in the middle of a tail.
        assert_eq!(run(&mut s, t, &one.map(|(b, a)| (-b, a + 500))), -1);
        assert_eq!(run(&mut s, t, &[(30, 2000), (50, 2010), (90, 2020), (60, 2100), (20, 2200), (9, 2300), (80, 2400), (120, 2410), (40, 2450), (10, 2500)]), 2);
        // A touch that hardly moved.
        assert_eq!(run(&mut s, t, &[(8, 4000), (12, 4010), (9, 4020)]), 0);
        // A mouse: every notch that is not in a hurry.
        assert_eq!(run(&mut s, t, &[(-120, 5000), (-120, 5100), (-120, 5300), (-120, 6000)]), -3);
    }
    /// Taken down from a touchpad.
    #[test]
    fn hard_swipes() {
        let hard = [(4982, 0), (534, 17), (547, 29), (899, 60), (305, 82), (613, 93), (485, 132), (745, 148), (362, 165), (348, 179), (728, 215), (282, 234), (322, 234), (366, 257), (322, 281), (348, 321), (84, 345), (189, 361), (115, 377), (88, 386), (102, 415), (57, 432), (48, 448), (36, 465), (22, 481), (17, 499), (14, 515), (4, 523)];
        let uneven = [(4982, 0), (574, 39), (361, 48), (701, 81), (181, 107), (494, 124), (300, 128), (675, 171), (13, 172), (212, 206), (163, 223), (150, 239), (128, 257), (114, 273), (88, 282), (124, 316)];
        let down = [(3902, 0), (600, 23), (772, 55), (388, 72), (401, 87), (723, 106), (309, 139), (375, 141), (423, 187), (406, 197), (432, 230), (128, 251), (220, 268), (141, 276), (172, 305), (93, 322), (92, 338), (71, 354), (53, 370), (44, 387), (31, 397), (40, 436), (13, 451), (4, 468)];
        let two = [(2121, 0), (194, 32), (154, 47), (115, 64), (105, 81), (84, 100), (75, 114), (44, 115), (71, 156), (13, 180), (22, 189), (9, 232), (4700, 634), (600, 682), (472, 689), (489, 732), (225, 733), (282, 781), (106, 798), (93, 816), (70, 830), (71, 867), (18, 868), (8, 889)];
        let t = Instant::now();
        assert_eq!([&hard[..], &uneven, &down, &two].map(|a| run(&mut Swipe::default(), t, a)), [1, 1, 1, 2]);
    }
    #[test]
    fn steps() {
        let t = Instant::now();
        let mut s = Steps::default();
        assert_eq!([50, 50, 50, -10, -110, 240].map(|b| s.take(b, 120, t)), [0, 0, 1, 0, -1, 2]);
    }
}
