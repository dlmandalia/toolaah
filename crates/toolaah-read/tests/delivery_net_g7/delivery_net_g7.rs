//! The G7 items by group: the `delivery_net_alloc_v` remainder property (G-61-2), the net guards
//! (G-61-4, G-61-13 / A4, A8, A19), members (A5, A20, scope), credits and the stamp identity
//! (G-61-10, G-61-12), invoice lines and links (A7 / A15, G-61-14) and the read path (G-61-5,
//! G-61-7, A16).

#[path = "credit.rs"]
mod credit;
#[path = "immut.rs"]
mod immut;
#[path = "link.rs"]
mod link;
#[path = "member.rs"]
mod member;
#[path = "read.rs"]
mod read;
#[path = "remainder.rs"]
mod remainder;
#[path = "sums.rs"]
mod sums;
