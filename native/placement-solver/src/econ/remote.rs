//! ECON_INFER_SOCK=<unix socket>: the attention net's forward runs on a GPU server (stronghold-rl
//! econ/full/attn/infer_server.py) instead of in the game thread. Game threads hand their decision (tokens + candidates) to a
//! batcher and block; the batcher's sender thread waits until fewer than ECON_INFER_INFLIGHT (2) batches are out, then sends
//! every waiting request (up to ECON_INFER_BMAX, 1024) as one message; its receiver thread hands each request its logits and
//! value. No timer: a batch leaves as soon as the server has room, so the batch size follows the load. Inputs go out as the
//! training samples store them (tf, cd as f16), as the CPU forward reads them (attn.rs h16).
//!
//! Wire format (little-endian), one connection per process:
//!   hello  → [MAGIC_HELLO u32][len u32][the net's path, utf-8]            ← [MAGIC_OK u32][len u32][message]  (len 0 = loaded)
//!   batch  → [MAGIC_BATCH u32][B u32][NT u32][NK u32][DYN u32] then tn B×u16, kc B×u16, ti NT×TI×i16, tf NT×TF×f16,
//!            cp NK×2×i16, cA NK×u16, cB NK×u16, cI NK×u16, cd NK×DYN×f16, ct NK×u8, cY NK×u8 (the 2-byte arrays first)
//!          ← [MAGIC_OUT u32][B u32][NK u32] then value B×f32, logits NK×f32 (each request's candidates in order)
//! Batches are answered in the order sent. A broken connection ends the process (exit 3): the trainer sees the failed rollout.
use super::cands::Cand;
use super::tokens::Toks;
use half::f16;
use std::collections::VecDeque;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(not(unix))] // Windows build (local test only): the remote batcher is unused here
use std::net::TcpStream as UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Condvar, Mutex, OnceLock};

pub const MAGIC_HELLO: u32 = 0x5348_4948; // "HISH"
pub const MAGIC_OK: u32 = 0x5348_4F4B;
pub const MAGIC_BATCH: u32 = 0x5348_4242;
pub const MAGIC_OUT: u32 = 0x5348_4F55;

struct Req { tn: u16, kc: u16, ti: Vec<i16>, tf: Vec<u16>, cp: Vec<i16>, ca: Vec<u16>, cb: Vec<u16>, ci: Vec<u16>, cd: Vec<u16>, ct: Vec<u8>, cy: Vec<u8>,
             reply: mpsc::SyncSender<(Vec<f32>, f32)> }

pub struct Remote { tx: mpsc::Sender<Req>, dyn_w: usize }

static R: OnceLock<Option<Remote>> = OnceLock::new();
static BATCHES: AtomicU64 = AtomicU64::new(0);
static REQS: AtomicU64 = AtomicU64::new(0);
static MAXB: AtomicU64 = AtomicU64::new(0);

fn fail(what: &str, e: impl std::fmt::Display) -> ! {
    eprintln!("ECON_INFER_SOCK: {}: {}", what, e);
    std::process::exit(3);
}
fn env_usize(k: &str, d: usize) -> usize { std::env::var(k).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(d) }

/// the batcher of this process, connected on the first call with ECON_INFER_SOCK set (`net`: the net file the server loads; the
/// CPU copy stays the reference); None without ECON_INFER_SOCK
pub fn init(net: &str, dyn_w: usize) -> Option<&'static Remote> {
    R.get_or_init(|| {
        let sock = std::env::var("ECON_INFER_SOCK").ok().filter(|s| !s.is_empty())?;
        let path = std::fs::canonicalize(net).unwrap_or_else(|e| fail(net, e));
        let mut s = UnixStream::connect(&sock).unwrap_or_else(|e| fail(&sock, e));
        let p = path.to_string_lossy().into_owned();
        let mut h = Vec::with_capacity(8 + p.len());
        h.extend_from_slice(&MAGIC_HELLO.to_le_bytes()); h.extend_from_slice(&(p.len() as u32).to_le_bytes()); h.extend_from_slice(p.as_bytes());
        s.write_all(&h).unwrap_or_else(|e| fail("hello", e));
        let mut hd = [0u8; 8];
        s.read_exact(&mut hd).unwrap_or_else(|e| fail("hello reply", e));
        let n = u32::from_le_bytes(hd[4..8].try_into().unwrap()) as usize;
        let mut msg = vec![0u8; n];
        s.read_exact(&mut msg).unwrap_or_else(|e| fail("hello reply", e));
        if u32::from_le_bytes(hd[..4].try_into().unwrap()) != MAGIC_OK || n > 0 { fail("server", String::from_utf8_lossy(&msg)); }
        let (tx, rx) = mpsc::channel::<Req>();
        let inflight: &'static (Mutex<usize>, Condvar) = Box::leak(Box::new((Mutex::new(0), Condvar::new())));
        let fifo: &'static Mutex<VecDeque<Vec<(mpsc::SyncSender<(Vec<f32>, f32)>, usize)>>> = Box::leak(Box::new(Mutex::new(VecDeque::new())));
        let (max_in, bmax) = (env_usize("ECON_INFER_INFLIGHT", 2).max(1), env_usize("ECON_INFER_BMAX", 1024).max(1));
        let mut w = s.try_clone().unwrap_or_else(|e| fail("clone", e));
        std::thread::spawn(move || sender(rx, &mut w, inflight, fifo, max_in, bmax, dyn_w));
        std::thread::spawn(move || receiver(&mut s, inflight, fifo));
        Some(Remote { tx, dyn_w })
    }).as_ref()
}
/// the batcher, once init ran with ECON_INFER_SOCK set
pub fn get() -> Option<&'static Remote> { R.get().and_then(|r| r.as_ref()) }
/// (batches, requests, largest batch) so far
pub fn stats() -> (u64, u64, u64) { (BATCHES.load(Ordering::Relaxed), REQS.load(Ordering::Relaxed), MAXB.load(Ordering::Relaxed)) }

impl Remote {
    /// (candidate logits, value) for one decision, as AttnNet::forward
    pub fn forward(&self, tk: &Toks, cands: &[Cand]) -> (Vec<f32>, f32) {
        let (n, kc, dw) = (tk.n(), cands.len(), self.dyn_w);
        let h = |x: f32| f16::from_f32(x).to_bits();
        let mut cd = Vec::with_capacity(kc * dw);
        for c in cands { cd.extend(c.dy[..dw].iter().map(|&x| h(x))); }
        let (reply, rx) = mpsc::sync_channel(1);
        let req = Req { tn: n as u16, kc: kc as u16, ti: tk.i.clone(), tf: tk.f.iter().map(|&x| h(x)).collect(),
            cp: tk.ptr.iter().flat_map(|p| [p[0], p[1]]).collect(), ca: cands.iter().map(|c| c.a).collect(), cb: cands.iter().map(|c| c.b).collect(),
            ci: cands.iter().map(|c| c.i).collect(), cd, ct: cands.iter().map(|c| c.t).collect(), cy: cands.iter().map(|c| c.y).collect(), reply };
        debug_assert!(n < 65536 && kc < 65536 && tk.ptr.len() == kc);
        if self.tx.send(req).is_err() { fail("batcher", "gone"); }
        let (lg, v) = rx.recv().unwrap_or_else(|e| fail("reply", e));
        debug_assert_eq!(lg.len(), kc);
        (lg, v)
    }
}

fn put16(b: &mut Vec<u8>, xs: impl Iterator<Item = u16>) { for x in xs { b.extend_from_slice(&x.to_le_bytes()); } }

fn sender(rx: mpsc::Receiver<Req>, w: &mut UnixStream, inflight: &(Mutex<usize>, Condvar), fifo: &Mutex<VecDeque<Vec<(mpsc::SyncSender<(Vec<f32>, f32)>, usize)>>>, max_in: usize, bmax: usize, dyn_w: usize) {
    let mut buf: Vec<u8> = Vec::new();
    while let Ok(first) = rx.recv() {
        {   // requests pile up in the channel while the server is busy
            let mut k = inflight.0.lock().unwrap();
            while *k >= max_in { k = inflight.1.wait(k).unwrap(); }
            *k += 1;
        }
        let mut reqs = vec![first];
        while reqs.len() < bmax { match rx.try_recv() { Ok(r) => reqs.push(r), Err(_) => break } }
        let (nt, nk): (usize, usize) = reqs.iter().fold((0, 0), |a, r| (a.0 + r.tn as usize, a.1 + r.kc as usize));
        buf.clear();
        for x in [MAGIC_BATCH, reqs.len() as u32, nt as u32, nk as u32, dyn_w as u32] { buf.extend_from_slice(&x.to_le_bytes()); }
        put16(&mut buf, reqs.iter().map(|r| r.tn));
        put16(&mut buf, reqs.iter().map(|r| r.kc));
        for r in &reqs { put16(&mut buf, r.ti.iter().map(|&x| x as u16)); }
        for r in &reqs { put16(&mut buf, r.tf.iter().copied()); }
        for r in &reqs { put16(&mut buf, r.cp.iter().map(|&x| x as u16)); }
        for r in &reqs { put16(&mut buf, r.ca.iter().copied()); }
        for r in &reqs { put16(&mut buf, r.cb.iter().copied()); }
        for r in &reqs { put16(&mut buf, r.ci.iter().copied()); }
        for r in &reqs { put16(&mut buf, r.cd.iter().copied()); }
        for r in &reqs { buf.extend_from_slice(&r.ct); }
        for r in &reqs { buf.extend_from_slice(&r.cy); }
        BATCHES.fetch_add(1, Ordering::Relaxed); REQS.fetch_add(reqs.len() as u64, Ordering::Relaxed); MAXB.fetch_max(reqs.len() as u64, Ordering::Relaxed);
        // the replies' slots go in before the batch leaves (the answer can come back before write_all returns)
        fifo.lock().unwrap().push_back(reqs.into_iter().map(|r| (r.reply, r.kc as usize)).collect());
        if let Err(e) = w.write_all(&buf) { fail("send", e); }
    }
}

fn receiver(s: &mut UnixStream, inflight: &(Mutex<usize>, Condvar), fifo: &Mutex<VecDeque<Vec<(mpsc::SyncSender<(Vec<f32>, f32)>, usize)>>>) {
    let mut hd = [0u8; 12];
    let mut body: Vec<u8> = Vec::new();
    loop {
        if let Err(e) = s.read_exact(&mut hd) { if e.kind() == std::io::ErrorKind::UnexpectedEof { fail("server closed", e) } else { fail("receive", e) } }
        let u = |i: usize| u32::from_le_bytes(hd[i * 4..i * 4 + 4].try_into().unwrap()) as usize;
        if u(0) != MAGIC_OUT as usize { fail("receive", format!("bad magic {:#x}", u(0))); }
        let (b, nk) = (u(1), u(2));
        body.resize(4 * (b + nk), 0);
        if let Err(e) = s.read_exact(&mut body) { fail("receive", e); }
        let f = |i: usize| f32::from_le_bytes(body[i * 4..i * 4 + 4].try_into().unwrap());
        let reps = fifo.lock().unwrap().pop_front().unwrap_or_else(|| fail("receive", "an answer with no batch out"));
        if reps.len() != b || reps.iter().map(|r| r.1).sum::<usize>() != nk { fail("receive", format!("answer of {} / {} for a batch of {}", b, nk, reps.len())); }
        let mut o = b;
        for (j, (tx, kc)) in reps.into_iter().enumerate() {
            let lg: Vec<f32> = (o..o + kc).map(f).collect();
            o += kc;
            let _ = tx.send((lg, f(j)));
        }
        let mut k = inflight.0.lock().unwrap();
        *k -= 1;
        inflight.1.notify_one();
    }
}
