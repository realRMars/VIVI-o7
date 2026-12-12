//! Standalone test of a possible miss schedule. No GPU or game data.
//! Compile as a test in the directory containing the sibling upload_pool.rs.
//! Each run holds one creator until all nine workers miss their recheck.
//! The comparison is a scheduling model, not a production implementation.
#![allow(dead_code)]
use std::sync::{Arc, Barrier, atomic::{AtomicBool, Ordering::SeqCst}};
use std::thread;
const ARENA: u64 = 32 << 20;
#[path = "upload_pool.rs"]
mod upload_pool;
use upload_pool::{Arena, Creation, Pool};

fn model(workers: usize, cap: bool) -> (usize, u64, usize) {
    let creation = Creation::new();
    let owner = creation.claim(true);
    assert!(!owner.bypass);
    let ready = Barrier::new(workers);
    let extra = AtomicBool::new(false);
    // There is no memory available before the first driver call returns.
    // A true result admits a new attempt. Others will retry on publication.
    let admitted = thread::scope(|scope| {
        let requests: Vec<_> = (0..workers).map(|_| scope.spawn(|| {
            ready.wait();
            let request = creation.claim(true);
            assert!(request.joined && request.bypass);
            !cap || extra.compare_exchange(false, true, SeqCst, SeqCst).is_ok()
        })).collect();
        requests.into_iter().map(|j| j.join().unwrap()).filter(|v| *v).count()
    });
    assert!(creation.claim(false).bypass);
    drop(owner);
    // Driver completions and pool cuts serialise under the real queue
    // lock. Replay those operations on one thread, using the actual pool.
    let mut pool = Pool::default();
    let mut holds = Vec::new();
    for id in 0..=workers {
        let fresh = (id <= admitted).then(|| Arena {
            buffer: Arc::new(id), data: std::ptr::null_mut(), used: 0,
        });
        let (cut, _) = pool.reserve(64 << 10, fresh).expect("all requests land");
        assert_eq!(cut.used, (id as u64 + 1) << 16);
        assert_eq!(*cut.buffer, 0);
        holds.push(Arc::clone(&cut.buffer));
    }
    assert_eq!(pool.counts.installed, 1);
    (admitted + 1, pool.counts.raced, holds.len())
}

#[test]
fn delayed_creator_and_nine_simultaneous_worker_misses() {
    for _ in 0..32 {
        assert_eq!(model(9, false), (10, 9, 10));
        assert_eq!(model(9, true), (2, 1, 10));
    }
    println!("32 paired schedules, 10 requests each. Uncapped 10 attempts and 9 spares. Modeled limit 2 attempts and 1 spare.");
}
