use crate::core::prefs::{load_prefs, portwatch_interval_duration};
use crate::ipc::dispatch::AppContext;
use crate::services::portwatch::{
    compute_next_check_utc, load_cache, refresh_live_background,
};
use chrono::{DateTime, Utc};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const SCHEDULER_MAX_SLEEP_CHUNK: Duration = Duration::from_secs(60);
const ERROR_RETRY_BACKOFF: Duration = Duration::from_secs(300);

#[derive(Debug, Default)]
struct SchedulerControl {
    stop: bool,
    wake_generation: u64,
    started: bool,
}

/// Zero-idle-CPU background scheduler for PortWatch VI live tracking.
///
/// - Parks indefinitely on a `Condvar` when `portwatch_enabled == false` or
///   `portwatch_update_interval == "manual"` (0.00% CPU, zero timers).
/// - When enabled with a timed cadence (default `"daily"` = 24h), checks immediately
///   on startup if `now - last_checked_utc >= interval`, then sleeps in interruptible
///   60-second `Condvar::wait_timeout` chunks.
/// - Exits and joins cleanly in `<1ms` when `stop_and_join()` is called on shutdown.
pub struct PortWatchScheduler {
    ctrl: Arc<(Mutex<SchedulerControl>, Condvar)>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl Default for PortWatchScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl PortWatchScheduler {
    pub fn new() -> Self {
        Self {
            ctrl: Arc::new((Mutex::new(SchedulerControl::default()), Condvar::new())),
            handle: Mutex::new(None),
        }
    }

    /// Starts the background scheduler thread once. Safe to call repeatedly (idempotent).
    /// Callers MUST NOT call `start()` during `--screenshot-view` QA runs.
    pub fn start(&self, ctx: Arc<AppContext>) {
        let mut guard = self.ctrl.0.lock().unwrap();
        if guard.started {
            return;
        }
        guard.stop = false;
        guard.started = true;
        drop(guard);

        let ctrl = Arc::clone(&self.ctrl);
        let builder = std::thread::Builder::new().name("portwatch-scheduler".to_string());
        if let Ok(join) = builder.spawn(move || run_scheduler_loop(ctx, ctrl)) {
            *self.handle.lock().unwrap() = Some(join);
        } else {
            let mut g = self.ctrl.0.lock().unwrap();
            g.started = false;
        }
    }

    /// Immediately wakes the parked scheduler after `portwatch_enabled` or
    /// `portwatch_update_interval` changes.
    pub fn notify_schedule_changed(&self) {
        let (lock, cvar) = &*self.ctrl;
        let mut guard = lock.lock().unwrap();
        guard.wake_generation = guard.wake_generation.wrapping_add(1);
        cvar.notify_all();
    }

    /// Signals the scheduler thread to stop and cleanly joins it (zero thread leaks).
    pub fn stop_and_join(&self) {
        {
            let (lock, cvar) = &*self.ctrl;
            let mut guard = lock.lock().unwrap();
            guard.stop = true;
            guard.wake_generation = guard.wake_generation.wrapping_add(1);
            cvar.notify_all();
        }
        if let Some(handle) = self.handle.lock().unwrap().take() {
            let _ = handle.join();
        }
        let mut guard = self.ctrl.0.lock().unwrap();
        guard.started = false;
    }

    pub fn is_running(&self) -> bool {
        self.ctrl.0.lock().unwrap().started
    }
}

impl Drop for PortWatchScheduler {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

/// Computes how long remains before the next scheduled PortWatch check is due.
/// Returns `Duration::ZERO` if never checked before or if `last_checked_utc + interval <= now`.
pub fn duration_until_next_check(
    last_checked_utc: Option<&str>,
    interval: Duration,
    now: DateTime<Utc>,
) -> Duration {
    let Some(next_iso) = compute_next_check_utc(last_checked_utc, Some(interval)) else {
        return Duration::ZERO;
    };
    let Ok(next_dt) = DateTime::parse_from_rfc3339(&next_iso) else {
        return Duration::ZERO;
    };
    let next_utc = next_dt.with_timezone(&Utc);
    match (next_utc - now).to_std() {
        Ok(rem) => rem,
        Err(_) => Duration::ZERO,
    }
}

fn run_scheduler_loop(ctx: Arc<AppContext>, ctrl: Arc<(Mutex<SchedulerControl>, Condvar)>) {
    let (lock, cvar) = &*ctrl;
    let mut last_error_at: Option<DateTime<Utc>> = None;

    loop {
        let seen_gen = {
            let guard = lock.lock().unwrap();
            if guard.stop {
                break;
            }
            guard.wake_generation
        };

        let prefs = load_prefs(&ctx.paths);
        let interval = if prefs.portwatch_enabled {
            portwatch_interval_duration(&prefs.portwatch_update_interval)
        } else {
            None
        };

        let Some(dur) = interval else {
            // Disabled or Manual: park completely with 0.00% CPU until schedule changes or shutdown.
            last_error_at = None;
            let mut guard = lock.lock().unwrap();
            while !guard.stop && guard.wake_generation == seen_gen {
                guard = cvar.wait(guard).unwrap();
            }
            continue;
        };

        let now = Utc::now();
        let cache = load_cache(&ctx.paths);
        let mut remaining = duration_until_next_check(cache.last_checked_utc.as_deref(), dur, now);

        // If the previous background attempt errored (e.g. offline), apply bounded backoff
        // so we never spin in a tight network retry loop while disconnected.
        if let Some(err_at) = last_error_at {
            let backoff = ERROR_RETRY_BACKOFF.min(dur);
            if let Ok(elapsed) = (now - err_at).to_std() {
                if elapsed < backoff {
                    remaining = remaining.max(backoff - elapsed);
                }
            }
        }

        if remaining.is_zero() {
            // Re-check stop flag before performing outbound WinHTTP I/O.
            if lock.lock().unwrap().stop {
                break;
            }
            match refresh_live_background(&ctx) {
                Ok(ok) => {
                    if ok {
                        last_error_at = None;
                    } else {
                        last_error_at = Some(Utc::now());
                    }
                }
                Err(_) => {
                    last_error_at = Some(Utc::now());
                }
            }
            continue;
        }

        let sleep_chunk = remaining.min(SCHEDULER_MAX_SLEEP_CHUNK);
        let guard = lock.lock().unwrap();
        if !guard.stop && guard.wake_generation == seen_gen {
            let _ = cvar.wait_timeout(guard, sleep_chunk).unwrap();
        }
    }
}
