//! Tiny `par_map` stays on the caller without initializing the worker pool. Structured tasks
//! publish work at registration, including singleton groups. This isolated process owns the
//! pool initialization observations; keep the tiny parallel-map checks first.

/// Doubles each element, and takes 20 µs for one if there is a context.
extern "C" fn double(context: *const u8, input: *const u8, output: *mut u8, start: i64, end: i64) -> i64 {
    for i in start as usize..end as usize {
        let begin = std::time::Instant::now();
        while !context.is_null() && begin.elapsed() < std::time::Duration::from_micros(20) {
            std::hint::spin_loop();
        }
        unsafe { *output.cast::<i64>().add(i) = *input.cast::<i64>().add(i) * 2 };
    }
    0
}

fn run(context: *const u8, count: i64, work_weight: i64) {
    let input: Vec<i64> = (0..count).collect();
    let output =
        unsafe { align_runtime::align_rt_par_map(context, input.as_ptr().cast(), count, 8, work_weight, double) };
    let values = unsafe { std::slice::from_raw_parts(output as *const i64, count as usize) };
    assert!(values.iter().zip(&input).all(|(value, x)| *value == x * 2), "count={count}");
    unsafe { align_runtime::align_rt_free(output) };
}

extern "C" fn double_tramp(_thunk: *const u8, env: *mut u8, slot: *mut u8, _err: *mut u8) -> i32 {
    unsafe { *(slot as *mut i64) = *(env as *const i64) * 2 };
    0
}

#[test]
fn tiny_par_map_skips_pool_and_registered_tasks_use_workers() {
    assert!(
        !align_runtime::align_rt_test_par_pool_initialized(),
        "the pool must not be touched before this fresh process does any parallel work"
    );

    // So few short elements that nobody looks at the clock, whatever else runs on this machine.
    run(std::ptr::null(), 8, 1);
    run(std::ptr::null(), 4096, 1);
    run(std::ptr::null(), 256, 2);
    run(std::ptr::null(), 1, 4);
    assert!(
        !align_runtime::align_rt_test_par_pool_initialized(),
        "a short par_map must not spin up the global worker pool"
    );

    // Slow elements start the pool, except on a host with one worker. Run this before the first structured task in this
    // process.
    run([0_u8].as_ptr(), 100, 4);
    let workers = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1);
    if workers > 1 {
        assert!(
            align_runtime::align_rt_test_par_pool_initialized(),
            "slow elements must initialize the pool on a multi-worker host"
        );
    } else {
        assert!(
            !align_runtime::align_rt_test_par_pool_initialized(),
            "a one-worker host must keep par_map caller-only without initializing the pool"
        );
    }
    // A singleton structured task is worker-eligible at registration, also on a one-core host.
    let tg = align_runtime::align_rt_tg_begin();
    let env = unsafe { align_runtime::align_rt_tg_alloc(tg, 8, 8) };
    unsafe { *(env as *mut i64) = 21 };
    let slot = unsafe { align_runtime::align_rt_tg_alloc(tg, 8, 8) };
    unsafe {
        align_runtime::align_rt_tg_register(
            tg,
            double_tramp,
            std::ptr::null(),
            env,
            slot,
            std::ptr::null_mut(),
            None,
        )
    };
    let err = unsafe { align_runtime::align_rt_tg_wait(tg) };
    assert!(err.is_null());
    assert_eq!(unsafe { *(slot as *const i64) }, 42);
    unsafe { align_runtime::align_rt_tg_end(tg) };
    assert!(
        align_runtime::align_rt_test_par_pool_initialized(),
        "a registered task must initialize the process worker pool"
    );

}
