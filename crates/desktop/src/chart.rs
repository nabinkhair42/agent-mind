//! What a chart needs to know of its numbers before it is drawn.

/// How many tokens lie between two lines of the grid, so that `lines` of them hold `most` and each has a short name.
pub fn step(most: i64, lines: i64) -> i64 {
    let mut ten = 1;
    loop {
        // Half of five is no whole number at the start.
        let short = [ten, 2 * ten, if ten > 1 { ten / 2 * 5 } else { 5 }, 5 * ten];
        if let Some(step) = short.into_iter().find(|step| step * lines >= most) {
            return step;
        }
        ten *= 10;
    }
}

/// The largest first, each in a column of its own while it is wide enough, and then two in each column.
pub fn columns<T: Copy>(parts: &[T], size: impl Fn(&T) -> i64) -> Vec<Vec<T>> {
    let mut parts = parts.to_vec();
    parts.sort_by_key(|part| -size(part));
    let all = parts.iter().map(&size).sum::<i64>();
    let alone = parts.iter().take_while(|part| size(part) * 100 >= all * 15).count();
    parts[..alone].chunks(1).chain(parts[alone..].chunks(2)).map(<[T]>::to_vec).collect()
}

/// A smooth line through all the values, with `between` pieces from one to the next. It never rises above a peak or falls
/// below zero, as the smooth line of the kit does: nobody used less than no tokens. The method is that of Fritsch and Carlson.
pub fn smooth(values: &[f64], between: usize) -> Vec<f64> {
    let Some(last) = values.last() else { return Vec::new() };
    let rises: Vec<f64> = values.windows(2).map(|two| two[1] - two[0]).collect();
    let slope = |ix: usize| match (ix.checked_sub(1).and_then(|ix| rises.get(ix)), rises.get(ix)) {
        (Some(a), Some(b)) if a * b > 0. => 2. * a * b / (a + b),
        (None, Some(end)) | (Some(end), None) => *end,
        _ => 0.,
    };
    let mut line = Vec::with_capacity(values.len() * between);
    for (ix, rise) in rises.iter().enumerate() {
        let from = values[ix];
        let out = slope(ix);
        let into = slope(ix + 1);
        line.extend((0..between).map(|n| {
            let t = n as f64 / between as f64;
            from + rise * t * t * (3. - 2. * t) + out * t * (1. - t) * (1. - t) - into * t * t * (1. - t)
        }));
    }
    line.push(*last);
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smooth_line_meets_every_value_and_never_leaves_their_range() {
        let values = [83., 192., 74., 0., 0., 0., 45., 110., 139., 34., 0., 5.];
        let line = smooth(&values, 8);
        assert_eq!(line.len(), 11 * 8 + 1);
        for (ix, two) in values.windows(2).enumerate() {
            assert_eq!(line[ix * 8], two[0]);
            let (low, high) = (two[0].min(two[1]), two[0].max(two[1]));
            assert!(line[ix * 8..=ix * 8 + 8].iter().all(|v| (low - 1e-9..=high + 1e-9).contains(v)), "{ix}");
        }
        assert_eq!((smooth(&[], 8), smooth(&[4.], 8)), (vec![], vec![4.]));
    }

    #[test]
    fn large_parts_stand_alone_and_small_ones_in_pairs() {
        assert_eq!(columns(&[9, 54, 1, 17, 8, 6, 5], |n| *n), [vec![54], vec![17], vec![9, 8], vec![6, 5], vec![1]]);
        assert!(columns(&[], |n: &i64| *n).is_empty());
    }

    #[test]
    fn the_lines_of_the_grid_have_short_names() {
        assert_eq!(
            [0, 3, 4, 5, 21, 90, 192_000_000, 1_640_000_000].map(|most| step(most, 4)),
            [1, 1, 1, 2, 10, 25, 50_000_000, 500_000_000]
        );
    }
}
