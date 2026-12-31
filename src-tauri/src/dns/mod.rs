pub mod resolver;
pub mod server;
pub mod service;
/// The server task's lifecycle, split out of [`service`] so that file stays readable.
mod service_lifecycle;
#[cfg(test)]
pub(crate) mod testkit;
