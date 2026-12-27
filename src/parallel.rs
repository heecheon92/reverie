//! Read files on every core and use the results in their original order.
use std::{
    collections::HashMap,
    num::NonZero,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

/// Call `read` for all items at once, and `each` with one result at a time in item
/// order. A report must never depend on which file finishes first.
pub(crate) fn in_order<T: Sync, R: Send>(
    items: &[T],
    read: impl Fn(&T) -> R + Sync,
    mut each: impl FnMut(usize, R),
) {
    let cores = thread::available_parallelism().map_or(1, NonZero::get);
    let next = AtomicUsize::new(0);
    let (send, receive) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..cores.min(items.len()) {
            let (send, next, read) = (send.clone(), &next, &read);
            scope.spawn(move || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else { break };
                    if send.send((index, read(item))).is_err() {
                        break;
                    }
                }
            });
        }
        // The loop below ends when the last worker drops its sender.
        drop(send);
        let mut early = HashMap::new();
        let mut turn = 0;
        for (index, result) in receive {
            early.insert(index, result);
            while let Some(result) = early.remove(&turn) {
                each(turn, result);
                turn += 1;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::in_order;
    use std::{thread::sleep, time::Duration};

    #[test]
    fn results_arrive_in_order_whichever_finishes_first() {
        let items: Vec<u64> = (0..40).collect();
        let mut seen = Vec::new();
        in_order(
            &items,
            |n| {
                sleep(Duration::from_millis((40 - n) % 7));
                n * 2
            },
            |index, value| seen.push((index as u64, value)),
        );
        assert_eq!(seen, items.iter().map(|n| (*n, n * 2)).collect::<Vec<_>>());
        in_order(&[], |n: &u64| *n, |_, _| unreachable!());
    }
}
