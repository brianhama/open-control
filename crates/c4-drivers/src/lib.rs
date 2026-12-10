//! Driver package inspection and a restricted Lua 5.1 host.

#[cfg(all(feature = "lua51", feature = "luajit"))]
compile_error!("Lua 5.1 and LuaJIT workers must be built in separate dependency graphs");
#[cfg(not(any(feature = "lua51", feature = "luajit")))]
compile_error!("Select a Lua execution profile");
pub const VM_PROFILE: &str = if cfg!(feature = "luajit") {
    "LuaJIT"
} else {
    "Lua 5.1"
};

mod admission;
mod builtin_modules;
pub mod catalog;
mod crypto_api;
mod device_channel;
mod driver_router;
mod encryption;
mod filesystem;
mod http;
#[cfg(feature = "luajit")]
mod jit;
mod json_writer;
mod listeners;
mod native_persistence;
mod network;
mod network_server;
mod package;
mod persistence;
mod properties;
mod routing;
mod runtime;
mod supervisor;
mod tcp_client;
mod timers;
mod utility;
mod variables;
mod version_info;
mod worker;
mod xml_helper;

pub use admission::{DriverAdmissionError, validate_driver_admission};
pub use device_channel::DeviceDelivery;
pub use driver_router::{DriverObservation, DriverRouter, RouterLimits};
pub use encryption::{DecryptionError, EncryptedDriverCredentials, EncryptedScriptInfo};
pub use filesystem::DriverFilesystemConfig;
pub use network::NetworkConfig;
pub use package::{
    DriverMetadata, DriverPackage, PackageError, PackageLimits, Property, Proxy, Script,
};
pub use runtime::{DriverRuntime, HostEffect, RuntimeConfig, RuntimeError, SUPPORTED_APIS};
pub use supervisor::{SupervisedDriver, WorkerError, WorkerLimits};
pub use variables::DriverVariable;
pub use version_info::DriverVersionInfo;
pub use worker::{JitSetupFailure, WorkerRequest, WorkerResponse, worker_main};
