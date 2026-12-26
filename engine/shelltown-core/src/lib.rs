//! Protocol types and pure logic of the Shelltown engine.
//!
//! No dependency on the network, on processes, or on a database. Anything coming from an observed file is hostile.
pub mod artifacts;
pub mod capabilities;
pub mod codexlog;
pub mod deliverables;
pub mod derive;
pub mod desktop;
pub mod feedback;
pub mod fingerprint;
pub mod gitdetect;
pub mod handover;
pub mod ids;
pub mod knowledge;
pub mod label;
pub mod layout;
pub mod memory;
pub mod neutralize;
pub mod protocol;
pub mod pullrequest;
pub mod review;
pub mod rollout;
pub mod safeio;
pub mod sessionfile;
pub mod termio;
pub mod termlinks;
pub mod theme;
pub mod tools;
pub mod transcript;
pub mod visibility;
pub mod vtscreen;
