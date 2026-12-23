//! How long this computer has been awake. The timer cannot run on a computer
//! that sleeps or is switched off, so silence during that time is no fault.

use serde::{Deserialize, Serialize};

/// A moment on a clock that stops while the computer sleeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Awake {
    /// A number that changes at each start of the computer.
    boot: String,
    /// Seconds awake since then.
    seconds: u64,
}

impl Awake {
    /// `None` where the system does not tell.
    #[cfg(target_os = "linux")]
    pub fn now() -> Option<Self> {
        use rustix::time::{ClockId, clock_gettime};
        let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        Some(Self {
            boot: boot.trim().to_string(),
            seconds: u64::try_from(clock_gettime(ClockId::Monotonic).tv_sec).ok()?,
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn now() -> Option<Self> {
        None
    }

    /// Was the computer started again since `then`?
    pub fn is_same_start(&self, then: &Self) -> bool {
        self.boot == then.boot
    }

    /// Seconds awake between `then` and this moment, at least: nobody knows how
    /// long the computer stayed on before it was started again.
    pub fn since(&self, then: Option<&Self>) -> u64 {
        match then {
            Some(then) if then.boot == self.boot => self.seconds.saturating_sub(then.seconds),
            _ => self.seconds,
        }
    }

    #[cfg(test)]
    pub fn made_up(boot: &str, seconds: u64) -> Self {
        Self {
            boot: boot.into(),
            seconds,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn time_before_a_restart_is_not_guessed() {
        let now = Awake::made_up("b", 500);
        assert_eq!(now.since(Some(&Awake::made_up("b", 200))), 300);
        assert_eq!(now.since(Some(&Awake::made_up("a", 90_000))), 500);
        assert_eq!(now.since(None), 500);
        assert!(Awake::now().unwrap().seconds > 0);
    }
}
