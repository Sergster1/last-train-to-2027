//! What kind of instance the person is in, read from its id in VRChat's log. In a private one the camera stops by itself: see `Shared::arrive`.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Public, GroupPublic, GroupPlus, Group, FriendsPlus, Friends, InvitePlus, Invite, /** Something newer than this program. */ Unknown }

/// As far as the camera is concerned.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Place { /** On the way to another instance, or the log is still being read: nothing is sent. */ #[default] Unsure, /** The log says nothing. */ Blind, Here(Kind) }

impl Kind {
    /// From `wrld_...:12345~private(usr_...)~region(us)`, see vrchat.community/instances. Whatever is not known to be otherwise is `Unknown`, and that is private.
    pub fn of(id: &str) -> Kind {
        let mut parts = id.split('~');
        if !parts.next().and_then(|x| x.strip_prefix("wrld_")?.split_once(':')).is_some_and(|(w, n)| !w.is_empty() && !n.is_empty()) { return Kind::Unknown; }
        let (mut owner, mut access, mut ask) = ("", "", false);
        for x in parts {
            let (name, value) = match x.split_once('(') { Some((n, v)) => match v.strip_suffix(')') { Some(v) => (n, v), None => return Kind::Unknown }, None => (x, "") };
            match name {
                "private" | "hidden" | "friends" | "group" if owner.is_empty() && !value.is_empty() => owner = name,
                "groupAccessType" if access.is_empty() && !value.is_empty() => access = value,
                "canRequestInvite" => ask = true,
                "region" | "nonce" | "ageGate" | "strict" => {}
                _ => return Kind::Unknown,
            }
        }
        match (owner, access, ask) {
            ("", "", false) => Kind::Public,
            ("friends", "", false) => Kind::Friends,
            ("hidden", "", false) => Kind::FriendsPlus,
            ("private", "", false) => Kind::Invite,
            ("private", "", true) => Kind::InvitePlus,
            ("group", "members", false) => Kind::Group,
            ("group", "plus", false) => Kind::GroupPlus,
            ("group", "public", false) => Kind::GroupPublic,
            _ => Kind::Unknown,
        }
    }
    /// Why an id is `Unknown`, for the log: only the names of the words we do not know, never what stands in the brackets.
    pub fn odd(id: &str) -> String {
        const KNOWN: [&str; 9] = ["private", "hidden", "friends", "group", "groupAccessType", "canRequestInvite", "region", "nonce", "ageGate"];
        let names = id.split('~').skip(1).map(|x| x.split('(').next().unwrap_or("")).filter(|n| !KNOWN.contains(n) && *n != "strict");
        let names: Vec<_> = names.map(|n| if (1..=20).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphabetic()) { n } else { "(odd)" }).collect();
        if names.is_empty() { "the words are known, but not together".into() } else { format!("words not known: {}", names.join(", ")) }
    }
    pub fn private(self) -> bool { matches!(self, Kind::Invite | Kind::InvitePlus | Kind::Unknown) }
}

impl Place {
    /// The only word about the instance that the server gets, and only while a picture is sent.
    pub fn word(self) -> &'static str {
        match self {
            Place::Unsure => "", Place::Blind => "unseen",
            Place::Here(k) => match k { Kind::Public => "public", Kind::GroupPublic => "group public", Kind::GroupPlus => "group+", Kind::Group => "group", Kind::FriendsPlus => "friends+", Kind::Friends => "friends", Kind::InvitePlus => "invite+", Kind::Invite => "invite", Kind::Unknown => "unknown" },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_type() {
        let of = |tags: &str| Kind::of(&format!("wrld_11111111-2222-3333-4444-555555555555:48213{tags}"));
        for (tags, kind, private) in [
            ("", Kind::Public, false), ("~region(us)", Kind::Public, false), ("~ageGate~region(eu)", Kind::Public, false),
            ("~hidden(usr_1)~region(us)", Kind::FriendsPlus, false), ("~friends(usr_1)~region(jp)~nonce(ab-12)", Kind::Friends, false),
            ("~group(grp_1)~groupAccessType(members)~region(us)", Kind::Group, false), ("~group(grp_1)~groupAccessType(plus)", Kind::GroupPlus, false), ("~group(grp_1)~groupAccessType(members)~strict~region(us)", Kind::Group, false), ("~hidden(usr_1)~strict", Kind::FriendsPlus, false), ("~private(usr_1)~strict", Kind::Invite, true), ("~strict(usr_1)~group(grp_1)", Kind::Unknown, true), ("~group(grp_1)~groupAccessType(public)~ageGate~region(us)", Kind::GroupPublic, false),
            ("~private(usr_1)~region(us)", Kind::Invite, true), ("~private(usr_1)~canRequestInvite~region(us)", Kind::InvitePlus, true), ("~region(us)~canRequestInvite~private(usr_1)", Kind::InvitePlus, true),
            // Anything new, odd or contradictory is private.
            ("~group(grp_1)~region(us)", Kind::Unknown, true), ("~group(grp_1)~groupAccessType(secret)", Kind::Unknown, true), ("~groupAccessType(public)", Kind::Unknown, true), ("~canRequestInvite", Kind::Unknown, true),
            ("~hidden(usr_1)~private(usr_1)", Kind::Unknown, true), ("~private(usr_1)~hidden(usr_1)", Kind::Unknown, true), ("~hidden(usr_1)~canRequestInvite", Kind::Unknown, true),
            ("~close(usr_1)~region(us)", Kind::Unknown, true), ("~Private(usr_1)", Kind::Unknown, true), ("~private", Kind::Unknown, true), ("~hidden()", Kind::Unknown, true), ("~hidden(usr_1", Kind::Unknown, true), ("~", Kind::Unknown, true),
        ] { let k = of(tags); assert_eq!((k, k.private()), (kind, private), "{tags}"); }
        for (tags, says) in [("~group(grp_1)~brandNew(usr_1)~region(us)", "words not known: brandNew"), ("~usr_12345(x)", "words not known: (odd)"), ("~group(grp_1)~groupAccessType(secret)", "the words are known, but not together")] { assert_eq!(Kind::odd(&format!("wrld_1:48213{tags}")), says); }
        for id in ["", "wrld_", "wrld_1", "wrld_1:", "wrld_:1", "local:1", "usr_1:2~hidden(usr_1)"] { assert_eq!(Kind::of(id), Kind::Unknown, "{id}"); }
    }
}
