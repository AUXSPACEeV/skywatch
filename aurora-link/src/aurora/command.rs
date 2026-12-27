//! What every aurora command shares: the empty request and the macro for
//! read commands, plus [`RawCmd`] for anything not typed yet.

use mcumgr_toolkit::commands::McuMgrCommand;
use serde::Serialize;

/// The request of a command without arguments: an empty CBOR map
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Empty {}

/// Defines a read command without arguments: a struct holding the group,
/// and its [`McuMgrCommand`] impl.
///
/// ```ignore
/// read_command!(
///     /// `state` (ro)
///     StateCmd, id::STATE, State
/// );
/// ```
macro_rules! read_command {
    ($(#[$doc:meta])* $name:ident, $id:expr, $response:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy)]
        pub struct $name {
            /// SMP group the aurora commands are registered under
            pub group: u16,
            payload: $crate::aurora::Empty,
        }

        impl $name {
            /// The command in the given group (normally
            /// [`GROUP_ID`](crate::aurora::GROUP_ID))
            pub fn new(group: u16) -> Self {
                Self { group, payload: $crate::aurora::Empty {} }
            }
        }

        impl ::mcumgr_toolkit::commands::McuMgrCommand for $name {
            type Payload = $crate::aurora::Empty;
            type Response = $response;
            fn is_write_operation(&self) -> bool {
                false
            }
            fn group_id(&self) -> u16 {
                self.group
            }
            fn command_id(&self) -> u8 {
                $id
            }
            fn data(&self) -> &$crate::aurora::Empty {
                &self.payload
            }
        }
    };
}

/// Any command with an untyped payload and response:
/// for debugging and for commands this crate doesn't know yet
#[derive(Debug, Clone)]
pub struct RawCmd {
    /// false: read only
    pub write: bool,
    /// SMP group
    pub group: u16,
    /// Command ID
    pub id: u8,
    /// Request payload. An empty map for commands without arguments
    pub payload: ciborium::Value,
}

impl McuMgrCommand for RawCmd {
    type Payload = ciborium::Value;
    type Response = ciborium::Value;
    fn is_write_operation(&self) -> bool {
        self.write
    }
    fn group_id(&self) -> u16 {
        self.group
    }
    fn command_id(&self) -> u8 {
        self.id
    }
    fn data(&self) -> &ciborium::Value {
        &self.payload
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aurora::test_util::encode;

    #[test]
    fn empty_request_is_an_empty_map() {
        assert_eq!(encode(&Empty {}), vec![0xa0]);
    }
}
