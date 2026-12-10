//! Variable listeners with Boolean return values and synchronous callbacks.
use crate::{
    HostEffect, WorkerResponse,
    device_channel::{DeviceCallOperation, DeviceChannel, ReentrantCallback},
};
use mlua::{Lua, MultiValue, Table, Value};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
};

type Effects = Rc<dyn Fn() -> Vec<HostEffect>>;
pub(crate) type Notify = Rc<dyn Fn(&Lua, u32) -> mlua::Result<()>>;

pub(crate) fn watched(
    lua: &Lua,
    owner: u32,
    variable: u32,
    value: &str,
    max_bytes: usize,
) -> mlua::Result<bool> {
    if value.len() > max_bytes {
        return Err(error("watched variable value exceeds byte limit"));
    }
    match lua.globals().get::<Value>("OnWatchedVariableChanged")? {
        Value::Nil => Ok(false),
        Value::Function(callback) => {
            callback.call::<()>((owner, variable, value))?;
            Ok(true)
        }
        _ => Err(error("OnWatchedVariableChanged is not a function")),
    }
}
fn error(message: &str) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

#[derive(Clone)]
pub(crate) struct ListenerHost {
    pub self_id: u32,
    pub channel: Option<Rc<DeviceChannel>>,
    pub snapshot: Effects,
    pub drain: Effects,
    pub allow_execute: Rc<Cell<bool>>,
    pub max_bytes: usize,
    pub source_limit: usize,
    pub sink: crate::variables::Sink,
}
impl ListenerHost {
    fn exchange(
        &self,
        lua: &Lua,
        owner: u32,
        operation: DeviceCallOperation,
    ) -> mlua::Result<crate::DeviceDelivery> {
        let channel = self
            .channel
            .as_ref()
            .ok_or_else(|| error("variable listeners require a supervised DriverRouter"))?;
        let prepared = channel.prepare_operation(
            owner,
            String::new(),
            BTreeMap::new(),
            (self.snapshot)(),
            operation,
        )?;
        (self.drain)();
        channel.exchange(prepared, |callback| {
            let result = reenter(
                lua,
                callback,
                self.allow_execute.get(),
                self.source_limit,
                self.max_bytes,
            );
            WorkerResponse {
                ok: result.is_ok(),
                callback_invoked: result.as_ref().ok().copied(),
                timer_expirations: None,
                effects: (self.drain)(),
                error: result.err().map(|e| e.to_string()),
                partial_effects_available: true,
                effects_delivered_to_devices: false,
                jit_setup_failure: None,
                jit_fallback: None,
            }
        })
    }
}
pub(crate) fn reenter(
    lua: &Lua,
    callback: ReentrantCallback,
    allow: bool,
    source_limit: usize,
    max_bytes: usize,
) -> mlua::Result<bool> {
    match callback {
        ReentrantCallback::Command { command, params } => {
            crate::routing::execute(lua, &command, &params, allow, source_limit)
        }
        ReentrantCallback::WatchedVariable {
            device_id,
            variable_id,
            value,
        } => watched(lua, device_id, variable_id, &value, max_bytes),
    }
}
pub(crate) fn install(lua: &Lua, c4: &Table, host: ListenerHost) -> mlua::Result<Option<Notify>> {
    for api in [
        "RegisterVariableListener",
        "UnregisterVariableListener",
        "UnregisterAllVariableListeners",
    ] {
        let host = host.clone();
        c4.set(
            api,
            lua.create_function(
                move |lua, (_this, owner, variable): (Table, Option<u32>, Option<u32>)| {
                    let (owner, variable, operation) = match api {
                        "RegisterVariableListener" | "UnregisterVariableListener" => {
                            let owner = owner
                                .filter(|id| *id > 0)
                                .ok_or_else(|| error("variable owner must be positive"))?;
                            let variable = variable
                                .filter(|id| *id > 0)
                                .ok_or_else(|| error("variable ID must be positive"))?;
                            let operation = if api == "RegisterVariableListener" {
                                DeviceCallOperation::RegisterVariable {
                                    variable_id: variable,
                                }
                            } else {
                                DeviceCallOperation::UnregisterVariable {
                                    variable_id: variable,
                                }
                            };
                            (owner, variable, operation)
                        }
                        _ => (0, 0, DeviceCallOperation::UnregisterAllVariables),
                    };
                    let outcome = host.exchange(lua, owner, operation)?;
                    if let Some(message) = outcome.error {
                        return Err(error(&message));
                    }
                    if api == "RegisterVariableListener"
                        && outcome.succeeded
                        && owner != host.self_id
                    {
                        let value = outcome
                            .variable_value
                            .ok_or_else(|| error("listener registration omitted current value"))?;
                        if let Err(failure) = watched(lua, owner, variable, &value, host.max_bytes)
                        {
                            (host.sink)(HostEffect::ErrorLog {
                                message: format!("OnWatchedVariableChanged failed: {failure}"),
                            })?;
                        }
                    }
                    Ok(if api == "UnregisterAllVariableListeners" {
                        MultiValue::new()
                    } else {
                        MultiValue::from_vec(vec![Value::Boolean(outcome.succeeded)])
                    })
                },
            )?,
        )?;
    }
    Ok(host.channel.is_some().then(|| {
        Rc::new(move |lua: &Lua, variable: u32| {
            let outcome = host.exchange(
                lua,
                host.self_id,
                DeviceCallOperation::PublishVariable {
                    variable_id: variable,
                },
            )?;
            if let Some(message) = outcome.error {
                return Err(error(&message));
            }
            Ok(())
        }) as Notify
    }))
}

#[derive(Clone)]
pub(crate) struct PendingVariable {
    pub receiver: u32,
    pub owner: u32,
    pub variable: u32,
    pub value: String,
}

pub(crate) struct ListenerState {
    values: BTreeMap<(u32, u32), String>,
    listeners: BTreeMap<(u32, u32), BTreeSet<u32>>,
    pending: VecDeque<PendingVariable>,
    value_bytes: usize,
    pending_bytes: usize,
    registrations: usize,
    max_bytes: usize,
    max_pending: usize,
}
impl ListenerState {
    pub fn new(max_bytes: usize, max_pending: usize) -> Self {
        Self {
            values: BTreeMap::new(),
            listeners: BTreeMap::new(),
            pending: VecDeque::new(),
            value_bytes: 0,
            pending_bytes: 0,
            registrations: 0,
            max_bytes,
            max_pending,
        }
    }
    pub fn seed(&mut self, owner: u32, variable: u32, value: String) -> Result<(), String> {
        if owner == 0 || variable == 0 || value.len() > crate::worker::MAX_WORKER_FRAME {
            return Err("invalid variable snapshot".into());
        }
        let old = self.values.get(&(owner, variable)).map_or(0, String::len);
        let bytes = self
            .value_bytes
            .checked_sub(old)
            .and_then(|bytes| bytes.checked_add(value.len()))
            .ok_or("variable snapshot byte limit exceeded")?;
        if bytes > self.max_bytes
            || (!self.values.contains_key(&(owner, variable)) && self.values.len() >= 65_536)
        {
            return Err("variable snapshot capacity exceeded".into());
        }
        self.values.insert((owner, variable), value);
        self.value_bytes = bytes;
        Ok(())
    }
    pub fn register(
        &mut self,
        receiver: u32,
        owner: u32,
        variable: u32,
    ) -> Result<Option<String>, String> {
        let Some(value) = self.values.get(&(owner, variable)) else {
            return Ok(None);
        };
        let registered = self
            .listeners
            .get(&(owner, variable))
            .is_some_and(|ids| ids.contains(&receiver));
        if registered {
            return Ok(None);
        }
        if !registered
            && (self.registrations >= 65_536
                || self
                    .listeners
                    .values()
                    .filter(|ids| ids.contains(&receiver))
                    .count()
                    >= 4096)
        {
            return Err("variable listener capacity exceeded".into());
        }
        if self
            .listeners
            .entry((owner, variable))
            .or_default()
            .insert(receiver)
        {
            self.registrations += 1;
        }
        Ok(Some(value.clone()))
    }
    pub fn unregister(&mut self, receiver: u32, owner: u32, variable: u32) -> bool {
        let mut removed = false;
        if let Some(receivers) = self.listeners.get_mut(&(owner, variable)) {
            if receivers.remove(&receiver) {
                self.registrations -= 1;
                removed = true;
            }
            if receivers.is_empty() {
                self.listeners.remove(&(owner, variable));
            }
        }
        removed
    }
    pub fn remove_receiver(&mut self, receiver: u32) {
        self.listeners.retain(|_, receivers| {
            if receivers.remove(&receiver) {
                self.registrations -= 1;
            }
            !receivers.is_empty()
        });
        self.pending.retain(|pending| {
            if pending.receiver == receiver {
                self.pending_bytes -= pending.value.len();
                false
            } else {
                true
            }
        });
    }
    pub fn remove_variable(&mut self, owner: u32, variable: u32) {
        if let Some(value) = self.values.remove(&(owner, variable)) {
            self.value_bytes -= value.len();
        }
    }
    pub fn change(&mut self, owner: u32, variable: u32, value: String) -> Result<(), String> {
        let changed = self
            .values
            .get(&(owner, variable))
            .is_none_or(|old| old != &value);
        self.seed(owner, variable, value.clone())?;
        if changed {
            let count = self
                .listeners
                .get(&(owner, variable))
                .map_or(0, |receivers| {
                    receivers
                        .iter()
                        .filter(|receiver| **receiver != owner)
                        .count()
                });
            let bytes = value
                .len()
                .checked_mul(count)
                .ok_or("variable listener pending byte limit exceeded")?;
            if count > self.max_pending.saturating_sub(self.pending.len())
                || bytes > self.max_bytes.saturating_sub(self.pending_bytes)
            {
                return Err("variable listener pending queue capacity exceeded".into());
            }
            for receiver in self.listeners.get(&(owner, variable)).into_iter().flatten() {
                if *receiver == owner {
                    continue;
                }
                self.pending.push_back(PendingVariable {
                    receiver: *receiver,
                    owner,
                    variable,
                    value: value.clone(),
                });
                self.pending_bytes += value.len();
            }
        }
        Ok(())
    }
    pub fn next(&mut self) -> Option<PendingVariable> {
        while let Some(pending) = self.pending.pop_front() {
            self.pending_bytes -= pending.value.len();
            if self
                .listeners
                .get(&(pending.owner, pending.variable))
                .is_some_and(|ids| ids.contains(&pending.receiver))
            {
                return Some(pending);
            }
        }
        None
    }
    pub fn effects(&mut self, source: u32, effects: &[HostEffect]) -> Result<(), String> {
        for effect in effects {
            match effect {
                HostEffect::VariableAdded {
                    device_id,
                    variable,
                } if *device_id == source => {
                    self.seed(source, variable.id, variable.value.clone())?
                }
                HostEffect::VariableChanged {
                    device_id,
                    variable_id,
                    value,
                } if *device_id == source => self.change(source, *variable_id, value.clone())?,
                HostEffect::VariableDeleted {
                    device_id,
                    variable_id,
                } if *device_id == source => self.remove_variable(source, *variable_id),
                HostEffect::VariableAdded { .. }
                | HostEffect::VariableChanged { .. }
                | HostEffect::VariableDeleted { .. } => {
                    return Err("worker variable effect has a different owner".into());
                }
                _ => {}
            }
        }
        Ok(())
    }
}
