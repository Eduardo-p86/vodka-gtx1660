use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use super::*;

pub(crate) struct QueueGate(ID3D12Fence, Sender<()>);

impl QueueGate {
    pub(crate) fn new(host: &Host, queue: usize, timeout: Duration) -> Self {
        Self::on_queue(host, &host.queues[queue], timeout)
    }

    fn on_queue(host: &Host, queue: &ID3D12CommandQueue, timeout: Duration) -> Self {
        let fence: ID3D12Fence =
            unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        unsafe { queue.Wait(&fence, 1) }.unwrap();
        let (cancel, stopped) = channel();
        let watchdog_fence = fence.clone();
        // Keep a synchronous submission from hanging the suite if it
        // incorrectly waits for this queue before the test can resume it.
        std::thread::spawn(move || {
            if stopped.recv_timeout(timeout).is_err() {
                let _ = unsafe { watchdog_fence.Signal(1) };
            }
        });
        Self(fence, cancel)
    }

    pub(crate) fn is_closed(&self) -> bool {
        unsafe { self.0.GetCompletedValue() == 0 }
    }
}

impl Drop for QueueGate {
    fn drop(&mut self) {
        let result = unsafe { self.0.Signal(1) };
        let _ = self.1.send(());
        if !std::thread::panicking() {
            result.expect("release the host queue gate");
        }
    }
}

#[derive(Debug)]
pub(crate) struct QueueState {
    pub signalled: u64,
    pub completed: u64,
    pub waited_for_other: u64,
}

pub(crate) fn queue_state(host: &Host, queue: usize) -> QueueState {
    QueueState {
        signalled: host.signalled[queue].load(Ordering::Acquire),
        completed: unsafe { host.fences[queue].GetCompletedValue() },
        waited_for_other: host.waited.lock().unwrap_or_else(|e| e.into_inner())[queue],
    }
}

pub(crate) fn adapter_name(host: &Host) -> String {
    let adapter = host
        .adapter
        .as_ref()
        .expect("identify the test's D3D12 adapter");
    let description = unsafe { adapter.GetDesc1() }.expect("describe the test's D3D12 adapter");
    String::from_utf16_lossy(&description.Description)
        .trim_end_matches('\0')
        .to_owned()
}

#[test]
#[ignore = "requires a D3D12 adapter with graphics and copy queues"]
fn sparse_unmap_waits_for_pending_copies() {
    let host = host().expect("a D3D12 device with enhanced barriers");
    println!("D3D12 adapter: {}", adapter_name(host));
    let _submission = host.submitted.lock().unwrap();
    let gate = QueueGate::on_queue(host, &host.copy_queue, Duration::from_secs(5));
    let progress: ID3D12Fence =
        unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();

    // Publish the queued gate through the same fence as an outstanding upload.
    COPIES_UNSIGNALLED.store(true, Ordering::Relaxed);
    host.signal_copies();
    let pending = host.copy_sent.load(Ordering::Acquire);

    let ordered = host.tiles_after_copies();
    host.tiles_send(false, |graphics| {
        let waited = host.copy_waited.lock().unwrap()[crate::queues::GRAPHICS];
        assert_eq!(waited == pending, ordered, "new mapping copy policy");
        unsafe { graphics.Signal(&progress, 1) }.unwrap()
    });
    if !ordered {
        wait_for_marker(&progress, 1);
    }
    assert!(gate.is_closed(), "the copy gate timed out before the unmap");

    host.tiles_send(true, |graphics| {
        assert_eq!(
            host.copy_waited.lock().unwrap()[crate::queues::GRAPHICS],
            pending,
            "the unmap reached the graphics queue before the copy wait"
        );
        unsafe { graphics.Signal(&progress, 2) }.unwrap();
    });
    assert!(unsafe { host.copy_fence.GetCompletedValue() } < pending);
    assert_eq!(unsafe { progress.GetCompletedValue() }, if ordered { 0 } else { 1 });

    drop(gate);
    wait_for_marker(&progress, 2);
    assert!(unsafe { host.copy_fence.GetCompletedValue() } >= pending);
}

fn wait_for_marker(fence: &ID3D12Fence, value: u64) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let completed = unsafe { fence.GetCompletedValue() };
        assert_ne!(
            completed,
            u64::MAX,
            "device removed waiting for marker {value}"
        );
        if completed >= value {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for marker {value}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
#[ignore = "requires a D3D12 adapter with a copy queue"]
fn hardware_copy_retry_reads_every_byte_and_keeps_prior_lists_alive() {
    let host = host().expect("D3D12 adapter");
    println!("D3D12 adapter: {}", adapter_name(host));
    let _submission = host.submitted.lock().unwrap();
    let number = FINISHED.load(Ordering::Acquire) + 1;
    let n = 5 * copy_stream::LIST_LIMIT + 17;
    let size = (n * 4) as u64;
    let (src, ptr) = host.upload_buffer(Pool::Diagnostics, size).unwrap();
    let dst = host.read_back_buffer(Pool::Diagnostics, size).unwrap();
    let words: Vec<u32> = (0..n).map(|i| (i as u32).wrapping_mul(0x9317_7645)).collect();
    // SAFETY: src is mapped for the entire upload, with no GPU use yet.
    unsafe {
        std::ptr::copy_nonoverlapping(words.as_ptr().cast::<u8>(), ptr, size as usize);
        src.Unmap(0, None);
    }
    let copies: Vec<_> = (0..n).map(|i| CopyUp {
        class: CopyClass::Object,
        from: &src,
        to: &dst,
        at: (i * 4) as u64,
        offset: ((n - 1 - i) * 4) as u64,
        len: 4,
    }).collect();
    let class = 2 * CopyClass::Object as usize;
    let counts = || [class, class + 1, COPY_LIST_COUNT].map(|i| COPY_COUNTS[i].load(Ordering::Relaxed));
    let before = counts();
    // Block the first list while the following Close fails. Reusing its
    // allocator prematurely would invalidate work still queued on the GPU.
    let gate = QueueGate::on_queue(host, &host.copy_queue, Duration::from_secs(10));
    copy_stream::FAIL_CLOSE_AT.with(|v| v.set(2));
    host.copy_send(number, &copies);
    copy_stream::FAIL_CLOSE_AT.with(|v| assert_eq!(v.get(), 0));
    let after = counts();
    assert_eq!(after[0] - before[0], n as u64);
    assert_eq!(after[1] - before[1], size);
    assert_eq!(after[2] - before[2], 10);
    assert!(gate.is_closed());
    host.signal_copies();
    let mark = host.copy_sent.load(Ordering::Acquire);
    drop(gate);
    wait_for_marker(&host.copy_fence, mark);
    let mut ptr = std::ptr::null_mut();
    // SAFETY: all copies have completed and the resource covers n words.
    unsafe {
        dst.Map(0, None, Some(&mut ptr)).unwrap();
        let result = std::slice::from_raw_parts(ptr.cast::<u32>(), n);
        assert!(result.iter().eq(words.iter().rev()));
        dst.Unmap(0, Some(&D3D12_RANGE::default()));
    }
    COPY_LISTS.lock().unwrap().retain(|(submission, ..)| *submission != number);
    println!("{size} bytes verified across {} submitted lists", after[2] - before[2]);
}
