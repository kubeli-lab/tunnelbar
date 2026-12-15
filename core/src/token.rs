//! The link that opens Cloudflare's "create API token" page with Tunnelbar's permissions ticked.
//!
//! Cloudflare documents the format (API token template URLs). The page only pre-fills the form:
//! the user still chooses the scope and creates the token. Only the account-token form accepts
//! permission group ids, and Cloudflare calls the id the most reliable key (the documented short
//! keys are silently dropped when they do not match). The ids come from public datamines of
//! Cloudflare's permission-group listing (a Terraform gist and public projects), not from
//! Cloudflare's documentation. If one were wrong the dashboard would ignore that line and the
//! user would add that permission by hand. The tunnel permission is not in the link: its current
//! name, "Cloudflare One Connector: cloudflared", has no id that Cloudflare documents.

const BASE: &str = "https://dash.cloudflare.com/?to=/:account/api-tokens";

/// `(permission group id, type)`.
const PERMISSIONS: [(&str, &str); 4] = [
    // Access (applications and policies) Write: the application in front of the hostname.
    ("1e13c5124ca64b72b1969a67e8829049", "edit"),
    // Account Settings Read: list the account.
    ("c1fde68c7bcc44588cbb6ddbc16d6480", "read"),
    // DNS Write (zone): the hostname's record.
    ("4755a26eedb94da69e1066d98aa820be", "edit"),
    // Zone Read: find the zone of a hostname.
    ("c8fed203ed3043cba015a93ad1616f1f", "read"),
];

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The link. The scope (which account, which zone) is chosen in the dashboard.
pub fn template_url() -> String {
    let list: Vec<String> = PERMISSIONS
        .iter()
        .map(|(key, kind)| format!(r#"{{"key":"{key}","type":"{kind}"}}"#))
        .collect();
    let keys = encode(&format!("[{}]", list.join(",")));
    format!("{BASE}&permissionGroupKeys={keys}&name=Tunnelbar")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_carries_the_four_permissions_as_encoded_json() {
        let url = template_url();
        assert!(url.starts_with(
            "https://dash.cloudflare.com/?to=/:account/api-tokens&permissionGroupKeys="
        ));
        assert!(url.ends_with("&name=Tunnelbar"));
        let keys = url
            .split("permissionGroupKeys=")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .unwrap();
        assert!(!keys.contains(['"', '[', '{', ' ']), "not encoded: {keys}");
        // What the dashboard decodes is the JSON array Cloudflare documents.
        let decoded = decode(keys);
        let list: serde_json::Value = serde_json::from_str(&decoded).unwrap();
        let pairs: Vec<(String, String)> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    p["key"].as_str().unwrap().to_owned(),
                    p["type"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert_eq!(
            pairs,
            [
                ("1e13c5124ca64b72b1969a67e8829049", "edit"),
                ("c1fde68c7bcc44588cbb6ddbc16d6480", "read"),
                ("4755a26eedb94da69e1066d98aa820be", "edit"),
                ("c8fed203ed3043cba015a93ad1616f1f", "read"),
            ]
            .map(|(k, t)| (k.to_owned(), t.to_owned()))
        );
    }

    fn decode(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }
}
