//! The best one-to-one mapping between reference and hypothesis speakers: the one whose pairs
//! share the most scored samples. Exact, by dynamic programming over the subsets of the smaller
//! side, so it is bounded by [`SPEAKERS_SMALLER_MAX`] and [`SPEAKERS_LARGER_MAX`].

/// The most speakers the smaller side may name: the work grows with 2 to this power.
pub const SPEAKERS_SMALLER_MAX: usize = 12;
/// The most speakers the larger side may name.
pub const SPEAKERS_LARGER_MAX: usize = 1024;

/// The choice that means "this row is mapped to nobody".
const NOBODY: u8 = u8::MAX;

/// Samples shared by each reference speaker (row) and hypothesis speaker (column).
pub(crate) struct Overlap {
    /// Rows: reference speakers.
    pub rows: usize,
    /// Columns: hypothesis speakers.
    pub columns: usize,
    /// Row by row.
    pub cells: Vec<u64>,
}

impl Overlap {
    /// No samples shared yet.
    pub(crate) fn new(rows: usize, columns: usize) -> Overlap {
        Overlap {
            rows,
            columns,
            cells: vec![0; rows.saturating_mul(columns)],
        }
    }

    /// Adds `samples` to a pair.
    pub(crate) fn add(&mut self, row: usize, column: usize, samples: u64) {
        let index = row.saturating_mul(self.columns).saturating_add(column);
        if let Some(cell) = self.cells.get_mut(index) {
            *cell = cell.saturating_add(samples);
        }
    }

    /// The samples a pair shares.
    fn get(&self, row: usize, column: usize) -> u64 {
        let index = row.saturating_mul(self.columns).saturating_add(column);
        self.cells.get(index).copied().unwrap_or(0)
    }

    /// The same table with rows and columns swapped.
    fn transposed(&self) -> Overlap {
        let mut swapped = Overlap::new(self.columns, self.rows);
        for row in 0..self.rows {
            for column in 0..self.columns {
                swapped.add(column, row, self.get(row, column));
            }
        }
        swapped
    }
}

/// For each reference speaker, the hypothesis speaker it maps to, if any; none when a side
/// names more speakers than the bounds allow.
///
/// Ties: of the mappings that share the most samples, the one found first is kept: rows are
/// taken in order, "nobody" before any column, columns ascending, subsets ascending, and only a
/// strictly larger total replaces a kept one.
pub(crate) fn best_mapping(overlap: &Overlap) -> Option<Vec<Option<usize>>> {
    let smaller = overlap.rows.min(overlap.columns);
    let larger = overlap.rows.max(overlap.columns);
    if smaller > SPEAKERS_SMALLER_MAX || larger > SPEAKERS_LARGER_MAX {
        return None;
    }
    if overlap.columns <= overlap.rows {
        return assign(overlap);
    }
    let by_column = assign(&overlap.transposed())?;
    let mut by_row = vec![None; overlap.rows];
    for (column, row) in by_column.iter().enumerate() {
        if let Some(slot) = row.and_then(|row| by_row.get_mut(row)) {
            *slot = Some(column);
        }
    }
    Some(by_row)
}

/// The best mapping of every row to a distinct column or to nobody; columns are the smaller
/// side, at most [`SPEAKERS_SMALLER_MAX`].
fn assign(overlap: &Overlap) -> Option<Vec<Option<usize>>> {
    let subsets = 1_usize.checked_shl(u32::try_from(overlap.columns).ok()?)?;
    let mut best: Vec<Option<u64>> = vec![None; subsets];
    *best.first_mut()? = Some(0);
    let mut choices: Vec<u8> = Vec::with_capacity(overlap.rows.saturating_mul(subsets));
    for row in 0..overlap.rows {
        let (next, row_choices) = step(overlap, row, &best);
        best = next;
        choices.extend(row_choices);
    }
    let (mut taken, _) = best
        .iter()
        .enumerate()
        .filter_map(|(subset, total)| Some((subset, (*total)?)))
        .fold(
            (0, 0),
            |kept, found| if found.1 > kept.1 { found } else { kept },
        );
    let mut mapping = vec![None; overlap.rows];
    for row in (0..overlap.rows).rev() {
        let index = row.saturating_mul(subsets).saturating_add(taken);
        let column = choices.get(index).copied().unwrap_or(NOBODY);
        if column != NOBODY {
            let column = usize::from(column);
            taken &= !1_usize.checked_shl(u32::try_from(column).ok()?)?;
            *mapping.get_mut(row)? = Some(column);
        }
    }
    Some(mapping)
}

/// One row of the table: from the best totals of each subset of columns used so far, the best
/// totals after this row, and the choice that made each.
fn step(overlap: &Overlap, row: usize, best: &[Option<u64>]) -> (Vec<Option<u64>>, Vec<u8>) {
    let mut next: Vec<Option<u64>> = vec![None; best.len()];
    let mut row_choices = vec![NOBODY; best.len()];
    for (subset, total) in best.iter().enumerate() {
        let Some(total) = *total else {
            continue;
        };
        keep(&mut next, &mut row_choices, (subset, total), NOBODY);
        for column in 0..overlap.columns {
            let bit = 1_usize.checked_shl(u32::try_from(column).unwrap_or(u32::MAX));
            let Some(bit) = bit.filter(|bit| subset & bit == 0) else {
                continue;
            };
            let gained = total.saturating_add(overlap.get(row, column));
            let choice = u8::try_from(column).unwrap_or(NOBODY);
            keep(&mut next, &mut row_choices, (subset | bit, gained), choice);
        }
    }
    (next, row_choices)
}

/// Keeps `total` for `subset` when it beats what is kept there, with the choice that made it.
fn keep(next: &mut [Option<u64>], choices: &mut [u8], (subset, total): (usize, u64), choice: u8) {
    let Some(kept) = next.get_mut(subset) else {
        return;
    };
    if kept.is_none_or(|kept| total > kept) {
        *kept = Some(total);
        if let Some(slot) = choices.get_mut(subset) {
            *slot = choice;
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    unused_results
)]
mod tests {
    use super::*;

    fn table(rows: usize, columns: usize, cells: &[u64]) -> Overlap {
        Overlap {
            rows,
            columns,
            cells: cells.to_vec(),
        }
    }

    #[test]
    fn the_mapping_maximises_shared_samples_not_greedy_choice() {
        // Greedy would map row 0 to column 0 (10) and leave row 1 with column 1 (1): 11.
        // The best is row 0 to column 1 (9) and row 1 to column 0 (9): 18.
        let overlap = table(2, 2, &[10, 9, 9, 1]);
        assert_eq!(best_mapping(&overlap), Some(vec![Some(1), Some(0)]));
    }

    #[test]
    fn more_hypothesis_speakers_than_reference_ones_are_mapped_through_the_transpose() {
        let overlap = table(1, 3, &[1, 5, 2]);
        assert_eq!(best_mapping(&overlap), Some(vec![Some(1)]));
    }

    #[test]
    fn a_speaker_sharing_nothing_may_stay_unmapped_and_bounds_are_kept() {
        let overlap = table(2, 1, &[0, 4]);
        assert_eq!(best_mapping(&overlap), Some(vec![None, Some(0)]));
        let wide = Overlap::new(SPEAKERS_SMALLER_MAX + 1, SPEAKERS_SMALLER_MAX + 1);
        assert_eq!(best_mapping(&wide), None);
    }
}
