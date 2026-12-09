//! The interest hash (`docs/design/networking.md`, *What determinism is still for*, step 7).
//!
//! A client no longer holds the server's whole state, so the state hash cannot compare them.
//! What can be compared exactly is what the client was told: every few seconds the server
//! hashes, per client, the newest state of each relevant entity that client acknowledged,
//! with the number of the packet that carried it, and the client hashes the same of what it
//! holds. Replicas are integers, so equal is bit for bit. A difference is a protocol bug (or a
//! client's memory gone wrong): it is counted in `net.state` and repaired by sending that
//! client's entities whole ([`Server::resend_whole`](crate::Server::resend_whole)).
//!
//! An acknowledgement still on its way, or an entity that left in a packet the client has not
//! yet received, makes one check differ for a moment; the server repairs only after two checks
//! in a row differ ([`CHECK_MISSES_TO_REPAIR`]).

use gamecraft_math::StateHasher;
use gamecraft_world::EntityId;

use crate::replica::Replica;

/// How many checks in a row must differ before the server repairs a client.
pub const CHECK_MISSES_TO_REPAIR: u32 = 2;

/// The number of states and their hash: each as its entity's id, the number of the packet that
/// carried it and the replica's every field, in the order given (id order).
pub fn interest_hash<'a>(
    states: impl IntoIterator<Item = (EntityId, u64, &'a Replica)>,
) -> (u64, u64) {
    let mut hasher = StateHasher::new();
    let mut count = 0u64;
    for (id, seq, replica) in states {
        count = count.saturating_add(1);
        hasher.write_u64(id.0);
        hasher.write_u64(seq);
        hasher.write_u8(replica.kind.code());
        for v in replica.position_mm {
            hasher.write_i64(v);
        }
        for v in replica.rotation {
            hasher.write_u32(u32::from(v));
        }
        for v in replica.velocity_cms {
            hasher.write_i64(i64::from(v));
        }
        hasher.write_u8(replica.flags);
    }
    hasher.write_u64(count);
    (count, hasher.finish())
}
