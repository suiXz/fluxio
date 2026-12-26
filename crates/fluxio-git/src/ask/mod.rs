//! What git and SSH ask while an action runs, answered by the user in Fluxio.
//!
//! They start a program to ask something: Fluxio itself, which passes the question on to the open
//! app (`relay`). The action listens to it on a line of its own (`Work`).

mod key;
mod line;
mod memory;
mod published;
mod question;
mod relay;
mod wire;
mod work;

pub(crate) use key::{is_wrong_passphrase, ssh_keygen};
pub use line::Asked;
pub use memory::Answer;
pub use published::Published;
pub use question::{NewServer, Question};
pub(crate) use relay::VARIABLE;
pub use relay::relay;
pub use work::{News, Work};
