use crate::{HostEffect, variables::Sink};
use mlua::{AnyUserData, Function, Lua, Table, UserData, UserDataMethods, Value};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::{Rc, Weak},
    time::Instant,
};

#[derive(Clone, Debug)]
pub(crate) struct Timer {
    pub id: u32,
    pub due_ms: u64,
    pub period_ms: u64,
    pub repeating: bool,
    callback: Callback,
}

#[derive(Clone, Debug)]
enum Callback {
    Legacy,
    Modern(AnyUserData),
}

/// The active entry owns the Lua object. The object only weakly references the
/// host, and its callback is a Lua user value so closure cycles remain visible
/// to the Lua collector after expiration/cancellation.
struct TimerHandle {
    id: u32,
    store: Weak<RefCell<TimerStore>>,
    sink: Sink,
}

impl UserData for TimerHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_function("Cancel", |_, object: AnyUserData| {
            let handle = object.borrow::<Self>()?;
            if let Some(store) = handle.store.upgrade() {
                let mut store = store.borrow_mut();
                if store.timers.contains_key(&handle.id) {
                    (handle.sink)(HostEffect::TimerCanceled {
                        timer_id: handle.id,
                    })?;
                    store.timers.remove(&handle.id);
                }
            }
            object.set_user_value(Value::Nil)?;
            Ok(())
        });
    }
}
pub(crate) struct TimerStore {
    pub timers: BTreeMap<u32, Timer>,
    pub now_ms: u64,
    pub origin: Instant,
    next: u32,
}
impl TimerStore {
    pub fn current_ms(&self) -> u64 {
        self.now_ms
            .max(self.origin.elapsed().as_millis().min(u64::MAX as u128) as u64)
    }
}

pub(crate) fn install(lua: &Lua, c4: &Table, sink: Sink) -> mlua::Result<Rc<RefCell<TimerStore>>> {
    let store = Rc::new(RefCell::new(TimerStore {
        timers: BTreeMap::new(),
        now_ms: 0,
        origin: Instant::now(),
        next: 1,
    }));
    let add_store = store.clone();
    let add_sink = sink.clone();
    c4.set(
        "AddTimer",
        lua.create_function(
            move |_, (_this, interval, units, repeating): (Table, u32, String, Option<bool>)| {
                let multiplier = match units.as_str() {
                    "MILLISECONDS" => 1,
                    "SECONDS" => 1000,
                    "MINUTES" => 60_000,
                    "HOURS" => 3_600_000,
                    _ => return Err(mlua::Error::RuntimeError("unsupported timer units".into())),
                };
                let mut store = add_store.borrow_mut();
                if store.timers.len() >= 4096 {
                    return Err(mlua::Error::RuntimeError(
                        "timer count limit exceeded".into(),
                    ));
                }
                let id = store.next;
                store.next = store
                    .next
                    .checked_add(1)
                    .ok_or_else(|| mlua::Error::RuntimeError("timer ID space exhausted".into()))?;
                let period_ms = u64::from(interval) * multiplier;
                let due_ms = store
                    .current_ms()
                    .checked_add(period_ms)
                    .ok_or_else(|| mlua::Error::RuntimeError("timer deadline overflow".into()))?;
                let repeating = repeating.unwrap_or(false);
                add_sink(HostEffect::TimerScheduled {
                    timer_id: id,
                    delay_ms: period_ms,
                    repeating,
                })?;
                store.timers.insert(
                    id,
                    Timer {
                        id,
                        due_ms,
                        period_ms,
                        repeating,
                        callback: Callback::Legacy,
                    },
                );
                Ok(id)
            },
        )?,
    )?;
    let modern_store = store.clone();
    let modern_sink = sink.clone();
    c4.set(
        "SetTimer",
        lua.create_function(
            move |lua, (_this, delay, callback, repeating): (Table, f64, Function, Option<bool>)| {

                let delay = delay.trunc();
                if !delay.is_finite() || delay < 1.0 || delay > f64::from(i32::MAX) {
                    return Err(mlua::Error::RuntimeError("invalid timer delay (expected 1..2147483647 milliseconds)".into()));
                }
                let period_ms = delay as u64;
                let mut timers = modern_store.borrow_mut();
                if timers.timers.len() >= 4096 {
                    return Err(mlua::Error::RuntimeError("timer count limit exceeded".into()));
                }
                let id = timers.next;
                let next = id.checked_add(1).ok_or_else(|| mlua::Error::RuntimeError("timer ID space exhausted".into()))?;
                let due_ms = timers.current_ms().checked_add(period_ms).ok_or_else(|| mlua::Error::RuntimeError("timer deadline overflow".into()))?;
                let repeating = repeating.unwrap_or(false);
                let object = lua.create_userdata(TimerHandle {
                    id,
                    store: Rc::downgrade(&modern_store),
                    sink: modern_sink.clone(),
                })?;
                object.set_user_value(callback)?;
                modern_sink(HostEffect::TimerScheduled { timer_id: id, delay_ms: period_ms, repeating })?;
                timers.next = next;
                timers.timers.insert(id, Timer { id, due_ms, period_ms, repeating, callback: Callback::Modern(object.clone()) });
                Ok(object)
            },
        )?,
    )?;
    let kill_store = store.clone();
    c4.set(
        "KillTimer",
        lua.create_function(move |_, (_this, id): (Table, u32)| {
            let mut store = kill_store.borrow_mut();
            if store
                .timers
                .get(&id)
                .is_some_and(|timer| matches!(timer.callback, Callback::Legacy))
            {
                sink(HostEffect::TimerCanceled { timer_id: id })?;
                store.timers.remove(&id);
            }
            Ok(0u32)
        })?,
    )?;
    Ok(store)
}

/// Dispatch deadlines in stable order without holding a host borrow across Lua.
/// Modern repeats coalesce overdue intervals; legacy repeats retain their
/// existing one-callback-per-expiration behavior.
pub(crate) fn poll(
    lua: &Lua,
    store: &Rc<RefCell<TimerStore>>,
    elapsed_ms: u64,
    advance_clock: bool,
) -> mlua::Result<u32> {
    {
        let mut timers = store.borrow_mut();
        timers.now_ms = elapsed_ms.max(timers.now_ms);
    }
    let mut fired = 0;
    loop {
        let next = {
            let mut timers = store.borrow_mut();
            if advance_clock {
                timers.now_ms = timers.current_ms();
            }
            timers
                .timers
                .values()
                .filter(|timer| timer.due_ms <= timers.now_ms)
                .min_by_key(|timer| (timer.due_ms, timer.id))
                .cloned()
        };
        let Some(timer) = next else {
            return Ok(fired);
        };
        if fired >= 1024 {
            return Err(mlua::Error::RuntimeError(
                "timer callback batch limit exceeded".into(),
            ));
        }
        let skips = {
            let mut timers = store.borrow_mut();
            let skips = if timer.repeating && matches!(timer.callback, Callback::Modern(_)) {
                (timers.now_ms - timer.due_ms) / timer.period_ms
            } else {
                0
            };
            if timer.repeating {
                let due = if matches!(timer.callback, Callback::Modern(_)) {
                    // Same result as due + (skips + 1) * period, without an
                    // intermediate multiplication overflow at clock bounds.
                    timers.now_ms - (timers.now_ms - timer.due_ms) % timer.period_ms
                } else {
                    timer.due_ms
                };
                let due = due
                    .checked_add(timer.period_ms)
                    .ok_or_else(|| mlua::Error::RuntimeError("timer deadline overflow".into()))?;
                timers
                    .timers
                    .get_mut(&timer.id)
                    .expect("selected timer")
                    .due_ms = due;
            } else {
                timers.timers.remove(&timer.id);
            }
            skips
        };
        match timer.callback {
            Callback::Legacy => match lua.globals().get::<Value>("OnTimerExpired")? {
                Value::Nil => {}
                Value::Function(callback) => callback.call::<()>(timer.id)?,
                _ => {
                    return Err(mlua::Error::RuntimeError(
                        "OnTimerExpired is not a function".into(),
                    ));
                }
            },
            Callback::Modern(object) => {
                let callback: Function = object.user_value()?;
                let sink = object.borrow::<TimerHandle>()?.sink.clone();
                let result = if !timer.repeating {
                    // Release captured state even when the callback fails or
                    // the driver keeps the expired userdata in a global.
                    object.set_user_value(Value::Nil)?;
                    callback.call::<()>(object)
                } else {
                    callback.call::<()>((object, skips))
                };

                if let Err(error) = result {
                    sink(HostEffect::ErrorLog {
                        message: format!("SetTimer callback failed: {error}"),
                    })?;
                }
            }
        }
        fired += 1;
    }
}

pub(crate) fn shutdown(store: &Rc<RefCell<TimerStore>>) {
    // Release all Lua roots before DriverRuntime drops its Lua state. This
    // also breaks callbacks which capture C4 and its host registration closure.
    let timers = std::mem::take(&mut store.borrow_mut().timers);
    for timer in timers.into_values() {
        if let Callback::Modern(object) = timer.callback {
            let _ = object.set_user_value(Value::Nil);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timer_vm() -> (Lua, Rc<RefCell<TimerStore>>) {
        let lua = Lua::new();
        let c4 = lua.create_table().unwrap();
        let store = install(&lua, &c4, Rc::new(|_| Ok(()))).unwrap();
        store.borrow_mut().now_ms = 10_000;
        lua.globals().set("C4", c4).unwrap();
        (lua, store)
    }

    #[test]
    fn modern_timer_lua_gc_keeps_active_objects_and_releases_finished_captures() {
        let (lua, store) = timer_vm();
        lua.load(
            r#"
            weak = setmetatable({}, {__mode='v'})
            local function make_callback(label)
                local captured = { label }
                weak[label] = captured
                return function() assert(captured[1] ~= 'canceled') end
            end
            canceled = C4:SetTimer(100, make_callback('canceled'))
            canceled:Cancel()
            retained = C4:SetTimer(100, make_callback('expired'))
            C4:SetTimer(100, make_callback('unreferenced'))
            collectgarbage('collect')
            collectgarbage('collect')
            assert(weak.canceled == nil)
            assert(weak.expired ~= nil and weak.unreferenced ~= nil)
        "#,
        )
        .exec()
        .unwrap();
        assert_eq!(poll(&lua, &store, 10_100, false).unwrap(), 2);
        lua.gc_collect().unwrap();
        lua.gc_collect().unwrap();
        lua.load("assert(weak.expired == nil and weak.unreferenced == nil)")
            .exec()
            .unwrap();
    }

    #[test]
    fn modern_timer_invalid_values_fractional_delay_and_capacity_recovery() {
        let (lua, store) = timer_vm();
        lua.load(r#"
            for _, delay in ipairs({0, -1, 0.9, 2147483648, math.huge, -math.huge, 0/0}) do
                assert(not pcall(function() C4:SetTimer(delay, function() error('invalid timer ran') end) end))
            end
            assert(not pcall(function() C4:SetTimer(1, 'not a function') end))
            C4:SetTimer(1.9, function() fractional = true end)
        "#).exec().unwrap();
        assert_eq!(store.borrow().timers.len(), 1);
        assert_eq!(poll(&lua, &store, 10_001, false).unwrap(), 1);
        assert!(lua.globals().get::<bool>("fractional").unwrap());
        lua.load(
            r#"
            timers = {}
            for i = 1, 4096 do timers[i] = C4:SetTimer(100, function() end) end
            assert(not pcall(function() C4:SetTimer(1, function() end) end))
            assert(not pcall(function() C4:AddTimer(1, 'MILLISECONDS') end))
            timers[1]:Cancel()
            C4:SetTimer(100, function() end)
        "#,
        )
        .exec()
        .unwrap();
        assert_eq!(store.borrow().timers.len(), 4096);
        shutdown(&store);
        assert!(store.borrow().timers.is_empty());
    }

    #[test]
    fn modern_timer_resource_failures_do_not_install_timers_or_keep_callbacks() {
        let lua = Lua::new();
        let c4 = lua.create_table().unwrap();
        let store = install(
            &lua,
            &c4,
            Rc::new(|_| Err(mlua::Error::RuntimeError("effect limit".into()))),
        )
        .unwrap();
        lua.globals().set("C4", c4).unwrap();
        assert!(lua.load("C4:SetTimer(1, function() end)").exec().is_err());
        assert!(store.borrow().timers.is_empty());
        assert_eq!(store.borrow().next, 1);

        let (lua, store) = timer_vm();
        store.borrow_mut().now_ms = u64::MAX;
        assert!(lua.load("C4:SetTimer(1, function() end)").exec().is_err());
        assert!(store.borrow().timers.is_empty());
        store.borrow_mut().now_ms = 10_000;
        store.borrow_mut().next = u32::MAX;
        assert!(lua.load("C4:SetTimer(1, function() end)").exec().is_err());
        assert!(store.borrow().timers.is_empty());
    }

    #[test]
    fn modern_timer_callback_batches_are_bounded_without_dropping_pending_callbacks() {
        let (lua, store) = timer_vm();
        lua.load("count=0; for i=1,1025 do C4:SetTimer(1, function() count=count+1 end) end")
            .exec()
            .unwrap();
        assert!(
            poll(&lua, &store, 10_001, false)
                .unwrap_err()
                .to_string()
                .contains("batch limit")
        );
        assert_eq!(lua.globals().get::<u32>("count").unwrap(), 1024);
        assert_eq!(poll(&lua, &store, 10_001, false).unwrap(), 1);
        assert_eq!(lua.globals().get::<u32>("count").unwrap(), 1025);
    }
}
