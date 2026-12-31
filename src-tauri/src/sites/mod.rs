//! Sites: the model, its store, validation, folder detection, the Laravel doctor, the
//! add/update/remove pipeline and the read-only questions asked about the list.
pub mod detect;
pub mod doctor;
pub mod envfile;
mod envparse;
pub mod fixes;
pub mod model;
pub mod naming;
pub mod pathrules;
pub mod queries;
pub mod service;
pub mod store;
pub mod validate;
