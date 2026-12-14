//! Queue shuffling. The live queue and history belong to AppState.

#[cfg(test)]
use crate::library::models::Track;
use rand::seq::SliceRandom;

/// Shuffle upcoming entries, returning the original position of each occurrence.
pub(crate) fn shuffle_occurrences<T>(queue: &mut [T], playing: &mut Option<usize>) -> Vec<usize> {
    let current = playing.filter(|&index| index < queue.len());
    let mut order: Vec<_> = (0..queue.len()).collect();
    if let Some(index) = current {
        order.swap(0, index);
    }
    if let Some((_, upcoming)) = order.split_first_mut() {
        upcoming.shuffle(&mut rand::rng());
    }
    // Swap the owned entries into their new positions without cloning tracks.
    let mut source = order.clone();
    let mut position: Vec<_> = (0..queue.len()).collect();
    for (dest, &original) in order.iter().enumerate() {
        let from = position[original];
        let displaced = source[dest];
        queue.swap(dest, from);
        source.swap(dest, from);
        position[displaced] = from;
        position[original] = dest;
    }
    *playing = current.map(|_| 0);
    order
}

pub(crate) fn restore_occurrences<T>(
    queue: &mut [T],
    playing: &mut Option<usize>,
    mut order: Vec<usize>,
) {
    if queue.len() != order.len() {
        return;
    }
    *playing = playing.and_then(|index| order.get(index).copied());
    for source in 0..order.len() {
        while order[source] != source {
            let dest = order[source];
            order.swap(source, dest);
            queue.swap(source, dest);
        }
    }
}

#[cfg(test)]
fn shuffle_queue(mut queue: Vec<Track>, mut index: Option<usize>) -> (Vec<Track>, Option<usize>) {
    shuffle_occurrences(&mut queue, &mut index);
    (queue, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks() -> Vec<Track> {
        (0..6)
            .map(|id| Track {
                rating_key: id.to_string(),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn shuffle_preserves_current_and_every_queue_entry() {
        for index in [None, Some(0), Some(3), Some(5), Some(99)] {
            let (shuffled, current) = shuffle_queue(tracks(), index);
            if let Some(index) = index.filter(|&i| i < 6) {
                assert_eq!(current, Some(0));
                assert_eq!(shuffled[0].rating_key, index.to_string());
            } else {
                assert!(current.is_none());
                assert_eq!(shuffled[0].rating_key, "0");
            }
            let mut keys: Vec<_> = shuffled.iter().map(|t| t.rating_key.as_str()).collect();
            keys.sort_unstable();
            assert_eq!(keys, ["0", "1", "2", "3", "4", "5"]);
        }
    }

    #[test]
    fn empty_shuffle_has_no_current_track() {
        let (queue, index) = shuffle_queue(Vec::new(), Some(0));
        assert!(queue.is_empty());
        assert_eq!(index, None);
    }
}
