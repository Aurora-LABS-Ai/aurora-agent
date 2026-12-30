//! Isolated benchmark; count live requested allocation bytes (not process RSS).
use std::{alloc::{GlobalAlloc,Layout,System},sync::{Arc,atomic::{AtomicUsize,Ordering::Relaxed}},time::Instant};
use aurora_panels::terminal::screen::{Screen,HISTORY};

struct Counting;
static LIVE:AtomicUsize=AtomicUsize::new(0);
#[global_allocator] static ALLOC:Counting=Counting;
// SAFETY: preserve System's pointer, size and alignment contract. The counters
// are allocation-free; no other code in the panel uses this allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self,l:Layout)->*mut u8 {
        let p=unsafe{System.alloc(l)};
        if !p.is_null(){LIVE.fetch_add(l.size(),Relaxed);} p
    }
    unsafe fn dealloc(&self,p:*mut u8,l:Layout){LIVE.fetch_sub(l.size(),Relaxed);unsafe{System.dealloc(p,l)}}
}
fn main(){
    const MIB:usize=1024*1024;
    let screen=Arc::new(parking_lot::FairMutex::new(Screen::new(32,100)));
    let writer=screen.clone();
    let mut chunk=b"\x1b[32mPASS\x1b[0m synthetic output 12345678901234567890\r\n".repeat(180);
    chunk.truncate(8192);
    let begin=Instant::now();
    let work=std::thread::spawn(move ||{
        let mut samples=[0usize;5];
        for sample in &mut samples {
            for _ in 0..(10*MIB/chunk.len()) { writer.lock().feed(&chunk); }
            assert_eq!(writer.lock().vt().scrollback_len(),HISTORY);
            *sample=LIVE.load(Relaxed);
        }
        samples
    });
    let mut waits=Vec::with_capacity(4096);
    while !work.is_finished(){
        let now=Instant::now();
        let s=screen.lock();waits.push(now.elapsed().as_micros());
        std::hint::black_box(s.vt().cell(0,0));drop(s);
        std::thread::sleep(aurora_theme::motion::SWEEP_DELAY);
    }
    let live=work.join().unwrap();
    let elapsed=begin.elapsed().as_secs_f64();
    waits.sort_unstable();
    println!("50 MiB, {elapsed:.3}s, {:.2} MiB/s, live bytes every 10 MiB {live:?}, {} lock probes, p95 {} us, max {} us",50./elapsed,waits.len(),waits[waits.len()*95/100],waits.last().unwrap());
    assert!(live[4].abs_diff(live[0]) < MIB);
}
