//! Clustering in two stages. First, agglomerative clustering with average linkage on embeddings
//! measured from the clip's mean voice, which tells voices apart sharply but also splits one
//! voice by what it says; then `merge_alike` joins clusters whose own mean voices are alike,
//! which undoes those splits.
//!
//! Agglomerative clustering with average linkage. Every window starts as a cluster of its own;
//! the two clusters whose windows are most alike on average are joined, again and again, until
//! no pair is alike enough (the threshold) and, when the host gave a most-speakers figure, no
//! more clusters than that are left. Similarity is the cosine in thousandths; averages are
//! compared as exact fractions. Ties go to the pair with the lowest indexes, so the result is
//! always the same.

use kantha_core::similarity_permille;

use crate::reference::embed::mean_embedding;

/// The most windows one clip may have: five minutes of windows every quarter second.
pub(crate) const WINDOWS_MAX: usize = 1_200;

/// A table of summed similarities between clusters.
struct Table {
    size: usize,
    sums: Vec<i64>,
}

impl Table {
    fn get(&self, row: usize, column: usize) -> i64 {
        let index = row.saturating_mul(self.size).saturating_add(column);
        self.sums.get(index).copied().unwrap_or(0)
    }

    fn add(&mut self, row: usize, column: usize, value: i64) {
        let index = row.saturating_mul(self.size).saturating_add(column);
        if let Some(cell) = self.sums.get_mut(index) {
            *cell = cell.saturating_add(value);
        }
    }
}

/// A pair of clusters and their average similarity as a fraction.
#[derive(Clone, Copy)]
struct Candidate {
    left: usize,
    right: usize,
    sum: i64,
    pairs: i64,
}

impl Candidate {
    /// True when this pair is more alike on average than `other`.
    fn beats(&self, other: &Candidate) -> bool {
        let mine = i128::from(self.sum).saturating_mul(i128::from(other.pairs));
        let theirs = i128::from(other.sum).saturating_mul(i128::from(self.pairs));
        mine > theirs
    }

    /// True when the average is at least `threshold` thousandths.
    fn reaches(&self, threshold: i16) -> bool {
        i128::from(self.sum) >= i128::from(threshold).saturating_mul(i128::from(self.pairs))
    }
}

/// The cluster of each embedding, numbered from 0 in order of first appearance.
pub(crate) fn cluster(
    embeddings: &[Vec<i16>],
    threshold: i16,
    speakers_max: Option<usize>,
) -> Vec<usize> {
    let count = embeddings.len();
    let mut table = similarities(embeddings);
    let mut sizes: Vec<i64> = vec![1; count];
    let mut owner: Vec<usize> = (0..count).collect();
    let mut alive: Vec<bool> = vec![true; count];
    let mut clusters = count;
    // Bounded: every round joins two clusters, so it runs fewer than `count` times.
    while clusters > 1 {
        let Some(best) = best_pair(&table, &sizes, &alive) else {
            break;
        };
        let must = speakers_max.is_some_and(|most| clusters > most);
        if !best.reaches(threshold) && !must {
            break;
        }
        join(&mut table, (&mut sizes, &mut alive), best.left, best.right);
        for slot in &mut owner {
            if *slot == best.right {
                *slot = best.left;
            }
        }
        clusters = clusters.saturating_sub(1);
    }
    renumber(&owner)
}

/// The similarity of every pair of embeddings; an embedding with no direction counts as 0.
fn similarities(embeddings: &[Vec<i16>]) -> Table {
    let size = embeddings.len();
    let mut table = Table {
        size,
        sums: vec![0; size.saturating_mul(size)],
    };
    for (row, left) in embeddings.iter().enumerate() {
        for (column, right) in embeddings.iter().enumerate().skip(row.saturating_add(1)) {
            let similarity = i64::from(similarity_permille(left, right).unwrap_or(0));
            table.add(row, column, similarity);
            table.add(column, row, similarity);
        }
    }
    table
}

/// The living pair with the highest average similarity; ties to the lowest indexes.
fn best_pair(table: &Table, sizes: &[i64], alive: &[bool]) -> Option<Candidate> {
    let living: Vec<usize> = (0..table.size)
        .filter(|index| alive.get(*index).copied().unwrap_or(false))
        .collect();
    let mut best: Option<Candidate> = None;
    for (position, left) in living.iter().enumerate() {
        for right in living.iter().skip(position.saturating_add(1)) {
            let size = |index: usize| sizes.get(index).copied().unwrap_or(1);
            let candidate = Candidate {
                left: *left,
                right: *right,
                sum: table.get(*left, *right),
                pairs: size(*left).saturating_mul(size(*right)),
            };
            if best.is_none_or(|kept| candidate.beats(&kept)) {
                best = Some(candidate);
            }
        }
    }
    best
}

/// Joins cluster `right` into cluster `left`.
fn join(table: &mut Table, (sizes, alive): (&mut [i64], &mut [bool]), left: usize, right: usize) {
    for other in 0..table.size {
        let moved = table.get(right, other);
        table.add(left, other, moved);
        table.add(other, left, moved);
    }
    let right_size = sizes.get(right).copied().unwrap_or(0);
    if let Some(size) = sizes.get_mut(left) {
        *size = size.saturating_add(right_size);
    }
    if let Some(living) = alive.get_mut(right) {
        *living = false;
    }
}

/// Clusters joined, most alike first, while the raw mean embeddings of the two most alike are at
/// least `threshold` alike, and while there are more than `speakers_max`: a split the first
/// stage made inside one voice is undone here. `raw` are the windows' own embeddings, `labels`
/// their clusters; the result is renumbered in order of first appearance.
pub(crate) fn merge_alike(
    raw: &[Vec<i16>],
    labels: &[usize],
    threshold: i16,
    speakers_max: Option<usize>,
) -> Vec<usize> {
    let mut owner = labels.to_vec();
    // Bounded: every round joins two clusters or ends.
    loop {
        let centroids = centroids(raw, &owner);
        let Some((similarity, left, right)) = most_alike(&centroids) else {
            break;
        };
        let too_many = speakers_max.is_some_and(|most| centroids.len() > most);
        if similarity < threshold && !too_many {
            break;
        }
        for slot in &mut owner {
            if *slot == right {
                *slot = left;
            }
        }
    }
    renumber(&owner)
}

/// The mean raw embedding of each cluster, with its cluster number, by number.
fn centroids(raw: &[Vec<i16>], owner: &[usize]) -> Vec<(usize, Vec<i16>)> {
    let mut numbers: Vec<usize> = owner.to_vec();
    numbers.sort_unstable();
    numbers.dedup();
    numbers
        .into_iter()
        .map(|number| {
            let members = raw
                .iter()
                .zip(owner)
                .filter(|(_, cluster)| **cluster == number)
                .map(|(embedding, _)| (embedding.as_slice(), 1));
            (number, mean_embedding(members))
        })
        .collect()
}

/// The two most alike clusters and their likeness; ties to the lowest numbers.
fn most_alike(centroids: &[(usize, Vec<i16>)]) -> Option<(i16, usize, usize)> {
    let mut best: Option<(i16, usize, usize)> = None;
    for (position, (left, first)) in centroids.iter().enumerate() {
        for (right, second) in centroids.iter().skip(position.saturating_add(1)) {
            let similarity = similarity_permille(first, second).unwrap_or(0);
            if best.is_none_or(|(most, _, _)| similarity > most) {
                best = Some((similarity, *left, *right));
            }
        }
    }
    best
}

/// Cluster ids renumbered from 0 in order of first appearance.
fn renumber(owner: &[usize]) -> Vec<usize> {
    let mut seen: Vec<usize> = Vec::new();
    owner
        .iter()
        .map(|cluster| {
            if let Some(position) = seen.iter().position(|known| known == cluster) {
                position
            } else {
                seen.push(*cluster);
                seen.len().saturating_sub(1)
            }
        })
        .collect()
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    unused_results
)]
mod tests {
    use super::*;

    #[test]
    fn alike_embeddings_join_and_others_stay_apart() {
        let embeddings = vec![
            vec![100, 0, 0],
            vec![0, 100, 0],
            vec![99, 5, 0],
            vec![2, 98, 1],
            vec![0, 0, 100],
        ];
        assert_eq!(cluster(&embeddings, 800, None), vec![0, 1, 0, 1, 2]);
        assert_eq!(cluster(&embeddings, 800, Some(2)).iter().max(), Some(&1));
        assert_eq!(cluster(&[], 800, None), Vec::<usize>::new());
    }
}
