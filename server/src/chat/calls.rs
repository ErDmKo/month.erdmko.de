use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an unanswered call rings before expiring with `CALL_END_REASON_TIMEOUT`.
pub const CALL_RING_TIMEOUT: Duration = Duration::from_secs(35);

/// Hard upper bound on simultaneous in-memory ringing calls (`~32 KB` worst-case).
///Checked before inserting so `calls` / `wallet_call` can never grow past this ceiling.
pub const MAX_ACTIVE_RINGING_CALLS: usize = 64;

/// Maximum `ClientCallInitiate` attempts allowed per caller wallet inside `INITIATE_RATE_WINDOW`.
pub const MAX_INITIATES_PER_WINDOW: usize = 5;

/// Sliding window for per-caller `ClientCallInitiate` burst protection.
pub const INITIATE_RATE_WINDOW: Duration = Duration::from_secs(60);

/// Hard upper bound on tracked caller entries in `initiate_windows` (`~160 KB` worst-case).
/// On overflow after pruning expired windows, the registry fails closed with `RateLimitError::TableFull`.
pub const MAX_RATE_LIMIT_ENTRIES: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveCall<T> {
    pub call_id: u32,
    pub caller_wallet: String,
    pub callee_wallet: String,
    pub caller_origin: T,
    pub created_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateLimitError {
    CallerBurstExceeded,
    TableFull,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InitiateOutcome<T> {
    Ringing(u32),
    GlareMatched(ActiveCall<T>),
    CallerAlreadyActive,
    TargetOffline,
    TargetBusy,
    CapacityExceeded { active_calls: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallActionError {
    NotFound,
    Forbidden,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DisconnectCallOutcome<T> {
    /// The caller closed the exact tab (`caller_origin`) that initiated the outgoing call.
    CallerOriginDisconnected(ActiveCall<T>),
    /// The callee closed their last open WebSocket connection while a call was ringing.
    CalleeWentOffline(ActiveCall<T>),
}

struct CallRegistryInner<T> {
    next_call_id: u32,
    calls: HashMap<u32, ActiveCall<T>>,
    wallet_call: HashMap<String, u32>,
    initiate_windows: HashMap<String, VecDeque<Instant>>,
}

impl<T> CallRegistryInner<T> {
    fn new() -> Self {
        Self {
            next_call_id: 1,
            calls: HashMap::new(),
            wallet_call: HashMap::new(),
            initiate_windows: HashMap::new(),
        }
    }

    fn remove_call(&mut self, call_id: u32) -> Option<ActiveCall<T>> {
        let call = self.calls.remove(&call_id)?;
        if self.wallet_call.get(&call.caller_wallet) == Some(&call_id) {
            self.wallet_call.remove(&call.caller_wallet);
        }
        if self.wallet_call.get(&call.callee_wallet) == Some(&call_id) {
            self.wallet_call.remove(&call.callee_wallet);
        }
        Some(call)
    }

    fn purge_stale_calls(&mut self, now: Instant, ring_timeout: Duration) {
        let stale_ids: Vec<u32> = self
            .calls
            .iter()
            .filter_map(|(&id, call)| {
                (now.saturating_duration_since(call.created_at) >= ring_timeout).then_some(id)
            })
            .collect();
        for id in stale_ids {
            self.remove_call(id);
        }
    }

    fn allocate_call_id(&mut self) -> u32 {
        loop {
            let candidate = self.next_call_id;
            self.next_call_id = self.next_call_id.wrapping_add(1);
            if self.next_call_id == 0 {
                self.next_call_id = 1;
            }
            if candidate != 0 && !self.calls.contains_key(&candidate) {
                return candidate;
            }
        }
    }

    fn prune_rate_windows(&mut self, now: Instant, window: Duration) {
        self.initiate_windows.retain(|_, timestamps| {
            while let Some(&front) = timestamps.front() {
                if now.saturating_duration_since(front) >= window {
                    timestamps.pop_front();
                } else {
                    break;
                }
            }
            !timestamps.is_empty()
        });
    }
}

pub struct CallRegistry<T> {
    inner: Mutex<CallRegistryInner<T>>,
    max_active_calls: usize,
    max_initiates_per_window: usize,
    initiate_window: Duration,
    max_rate_limit_entries: usize,
    ring_timeout: Duration,
}

impl<T> CallRegistry<T> {
    pub fn new() -> Self {
        Self::with_limits(
            MAX_ACTIVE_RINGING_CALLS,
            MAX_INITIATES_PER_WINDOW,
            INITIATE_RATE_WINDOW,
            MAX_RATE_LIMIT_ENTRIES,
            CALL_RING_TIMEOUT,
        )
    }

    pub fn with_limits(
        max_active_calls: usize,
        max_initiates_per_window: usize,
        initiate_window: Duration,
        max_rate_limit_entries: usize,
        ring_timeout: Duration,
    ) -> Self {
        Self {
            inner: Mutex::new(CallRegistryInner::new()),
            max_active_calls,
            max_initiates_per_window,
            initiate_window,
            max_rate_limit_entries,
            ring_timeout,
        }
    }

    pub fn check_initiate_rate_limit(
        &self,
        caller_wallet: &str,
        now: Instant,
    ) -> Result<(), RateLimitError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());

        if let Some(timestamps) = guard.initiate_windows.get_mut(caller_wallet) {
            while let Some(&front) = timestamps.front() {
                if now.saturating_duration_since(front) >= self.initiate_window {
                    timestamps.pop_front();
                } else {
                    break;
                }
            }
            if timestamps.len() >= self.max_initiates_per_window {
                return Err(RateLimitError::CallerBurstExceeded);
            }
            timestamps.push_back(now);
            return Ok(());
        }

        if guard.initiate_windows.len() >= self.max_rate_limit_entries {
            guard.prune_rate_windows(now, self.initiate_window);
            if guard.initiate_windows.len() >= self.max_rate_limit_entries {
                return Err(RateLimitError::TableFull);
            }
        }

        let mut timestamps = VecDeque::with_capacity(self.max_initiates_per_window);
        timestamps.push_back(now);
        guard
            .initiate_windows
            .insert(caller_wallet.to_string(), timestamps);
        Ok(())
    }

    pub fn try_initiate(
        &self,
        caller_wallet: &str,
        callee_wallet: &str,
        caller_origin: T,
        callee_online: bool,
        callee_in_voice: bool,
        now: Instant,
    ) -> InitiateOutcome<T> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.purge_stale_calls(now, self.ring_timeout);

        // Glare check runs before capacity because matching a glare call *removes* an entry.
        if let Some(&existing_id) = guard.wallet_call.get(caller_wallet) {
            let is_glare = guard.calls.get(&existing_id).is_some_and(|existing| {
                existing.caller_wallet == callee_wallet && existing.callee_wallet == caller_wallet
            });
            if is_glare {
                let matched = guard
                    .remove_call(existing_id)
                    .expect("glare call must exist in calls map");
                return InitiateOutcome::GlareMatched(matched);
            }
            return InitiateOutcome::CallerAlreadyActive;
        }

        if !callee_online {
            return InitiateOutcome::TargetOffline;
        }

        if callee_in_voice || guard.wallet_call.contains_key(callee_wallet) {
            return InitiateOutcome::TargetBusy;
        }

        if guard.calls.len() >= self.max_active_calls {
            return InitiateOutcome::CapacityExceeded {
                active_calls: guard.calls.len(),
            };
        }

        let call_id = guard.allocate_call_id();
        let call = ActiveCall {
            call_id,
            caller_wallet: caller_wallet.to_string(),
            callee_wallet: callee_wallet.to_string(),
            caller_origin,
            created_at: now,
        };
        guard.wallet_call.insert(caller_wallet.to_string(), call_id);
        guard.wallet_call.insert(callee_wallet.to_string(), call_id);
        guard.calls.insert(call_id, call);
        InitiateOutcome::Ringing(call_id)
    }

    pub fn take_for_callee(
        &self,
        call_id: u32,
        wallet: &str,
    ) -> Result<ActiveCall<T>, CallActionError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(call) = guard.calls.get(&call_id) else {
            return Err(CallActionError::NotFound);
        };
        if call.callee_wallet != wallet {
            return Err(CallActionError::Forbidden);
        }
        Ok(guard
            .remove_call(call_id)
            .expect("verified call must exist in calls map"))
    }

    pub fn take_for_caller(
        &self,
        call_id: u32,
        wallet: &str,
    ) -> Result<ActiveCall<T>, CallActionError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(call) = guard.calls.get(&call_id) else {
            return Err(CallActionError::NotFound);
        };
        if call.caller_wallet != wallet {
            return Err(CallActionError::Forbidden);
        }
        Ok(guard
            .remove_call(call_id)
            .expect("verified call must exist in calls map"))
    }

    pub fn expire_call(&self, call_id: u32) -> Option<ActiveCall<T>> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove_call(call_id)
    }

    pub fn take_on_disconnect(
        &self,
        wallet: &str,
        disconnected_tab: &T,
        wallet_still_online: bool,
    ) -> Option<DisconnectCallOutcome<T>>
    where
        T: PartialEq,
    {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let call_id = *guard.wallet_call.get(wallet)?;
        let (is_caller_origin, is_callee) = {
            let call = guard.calls.get(&call_id)?;
            (
                call.caller_wallet == wallet && &call.caller_origin == disconnected_tab,
                call.callee_wallet == wallet,
            )
        };

        if is_caller_origin {
            let call = guard.remove_call(call_id)?;
            return Some(DisconnectCallOutcome::CallerOriginDisconnected(call));
        }

        if is_callee && !wallet_still_online {
            let call = guard.remove_call(call_id)?;
            return Some(DisconnectCallOutcome::CalleeWentOffline(call));
        }

        None
    }

    #[cfg(test)]
    pub fn active_call_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .calls
            .len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_call_id_wraps_without_zero_and_skips_active_ids() {
        let registry = CallRegistry::<u32>::new();
        let now = Instant::now();
        {
            let mut guard = registry.inner.lock().unwrap();
            guard.next_call_id = u32::MAX;
        }

        let first = registry.try_initiate("alice", "bob", 1, true, false, now);
        assert_eq!(first, InitiateOutcome::Ringing(u32::MAX));

        // Next ID wraps to 1 (never 0).
        let second = registry.try_initiate("carol", "dave", 2, true, false, now);
        assert_eq!(second, InitiateOutcome::Ringing(1));

        // If next_call_id is forced to collide with active ID 1, it skips to 2.
        {
            let mut guard = registry.inner.lock().unwrap();
            guard.next_call_id = 1;
        }
        let third = registry.try_initiate("erin", "frank", 3, true, false, now);
        assert_eq!(third, InitiateOutcome::Ringing(2));
    }

    #[test]
    fn capacity_ceiling_rejects_new_calls_while_glare_still_succeeds() {
        let registry = CallRegistry::<u32>::with_limits(
            1,
            5,
            Duration::from_secs(60),
            16,
            Duration::from_secs(35),
        );
        let now = Instant::now();

        assert_eq!(
            registry.try_initiate("alice", "bob", 10, true, false, now),
            InitiateOutcome::Ringing(1)
        );

        // Unrelated pair is rejected at capacity without inserting.
        assert_eq!(
            registry.try_initiate("carol", "dave", 20, true, false, now),
            InitiateOutcome::CapacityExceeded { active_calls: 1 }
        );
        assert_eq!(registry.active_call_count(), 1);

        // Glare (bob calling alice back) removes the existing call even at capacity!
        match registry.try_initiate("bob", "alice", 30, true, false, now) {
            InitiateOutcome::GlareMatched(call) => {
                assert_eq!(call.call_id, 1);
                assert_eq!(call.caller_wallet, "alice");
                assert_eq!(call.callee_wallet, "bob");
                assert_eq!(call.caller_origin, 10);
            }
            other => panic!("expected glare match, got {other:?}"),
        }
        assert_eq!(registry.active_call_count(), 0);
    }

    #[test]
    fn burst_rate_limit_and_table_ceiling_fail_closed() {
        let registry = CallRegistry::<u32>::with_limits(
            10,
            2,
            Duration::from_secs(60),
            2,
            Duration::from_secs(35),
        );
        let t0 = Instant::now();

        // Caller burst limit: 2 attempts allowed inside 60s, 3rd rejected.
        assert_eq!(registry.check_initiate_rate_limit("alice", t0), Ok(()));
        assert_eq!(
            registry.check_initiate_rate_limit("alice", t0 + Duration::from_secs(5)),
            Ok(())
        );
        assert_eq!(
            registry.check_initiate_rate_limit("alice", t0 + Duration::from_secs(10)),
            Err(RateLimitError::CallerBurstExceeded)
        );

        // Second distinct caller fills the 2-entry rate-limit table.
        assert_eq!(
            registry.check_initiate_rate_limit("bob", t0 + Duration::from_secs(10)),
            Ok(())
        );

        // Third distinct caller within the window fails closed (`TableFull`), without evicting alice/bob.
        assert_eq!(
            registry.check_initiate_rate_limit("carol", t0 + Duration::from_secs(20)),
            Err(RateLimitError::TableFull)
        );

        // Once the 60s window expires, pruning frees slots and carol succeeds.
        assert_eq!(
            registry.check_initiate_rate_limit("carol", t0 + Duration::from_secs(75)),
            Ok(())
        );
    }

    #[test]
    fn role_checks_protect_calls_from_third_parties() {
        let registry = CallRegistry::<u32>::new();
        let now = Instant::now();
        let InitiateOutcome::Ringing(call_id) =
            registry.try_initiate("alice", "bob", 1, true, false, now)
        else {
            panic!("expected Ringing");
        };

        assert_eq!(
            registry.take_for_callee(call_id, "charlie"),
            Err(CallActionError::Forbidden)
        );
        assert_eq!(
            registry.take_for_callee(call_id, "alice"),
            Err(CallActionError::Forbidden)
        );
        assert_eq!(
            registry.take_for_caller(call_id, "bob"),
            Err(CallActionError::Forbidden)
        );
        assert_eq!(
            registry.take_for_caller(call_id, "charlie"),
            Err(CallActionError::Forbidden)
        );
        // Call is still intact after rejected unauthorized attempts.
        assert_eq!(registry.active_call_count(), 1);

        let accepted = registry
            .take_for_callee(call_id, "bob")
            .expect("callee should be able to take call");
        assert_eq!(accepted.call_id, call_id);
        assert_eq!(registry.active_call_count(), 0);

        // Second accept (e.g. from another tab) gets NotFound.
        assert_eq!(
            registry.take_for_callee(call_id, "bob"),
            Err(CallActionError::NotFound)
        );
    }

    #[test]
    fn disconnect_cancels_on_caller_origin_and_keeps_alive_on_other_tabs() {
        let registry = CallRegistry::<u32>::new();
        let now = Instant::now();
        let InitiateOutcome::Ringing(call_id) =
            registry.try_initiate("alice", "bob", 101, true, false, now)
        else {
            panic!("expected Ringing");
        };

        // Alice closing a non-originating tab (102) keeps the call alive.
        assert_eq!(registry.take_on_disconnect("alice", &102, true), None);
        assert_eq!(registry.active_call_count(), 1);

        // Bob closing one tab while still online keeps the call alive.
        assert_eq!(registry.take_on_disconnect("bob", &201, true), None);
        assert_eq!(registry.active_call_count(), 1);

        // Alice closing her originating tab (101) cancels the call EVEN IF she has another tab online!
        match registry.take_on_disconnect("alice", &101, true) {
            Some(DisconnectCallOutcome::CallerOriginDisconnected(call)) => {
                assert_eq!(call.call_id, call_id);
            }
            other => panic!("expected CallerOriginDisconnected, got {other:?}"),
        }
        assert_eq!(registry.active_call_count(), 0);

        // Fresh call: Bob closing his last tab triggers CalleeWentOffline.
        let InitiateOutcome::Ringing(call_id_2) =
            registry.try_initiate("alice", "bob", 103, true, false, now)
        else {
            panic!("expected Ringing");
        };
        match registry.take_on_disconnect("bob", &202, false) {
            Some(DisconnectCallOutcome::CalleeWentOffline(call)) => {
                assert_eq!(call.call_id, call_id_2);
            }
            other => panic!("expected CalleeWentOffline, got {other:?}"),
        }
        assert_eq!(registry.active_call_count(), 0);
    }
}
