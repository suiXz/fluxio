//! The SSH keys that the big sites publish.

use super::question::NewServer;

/// What a site says of the key that a server shows under its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Published {
    /// The key is the one published by this site.
    Same(&'static str),
    /// This site publishes another one: the server is not to be trusted.
    Other(&'static str),
    /// Nothing is known of this server, or of this type of key.
    Unknown,
}

struct Site {
    name: &'static str,
    servers: &'static [&'static str],
    /// ED25519, ECDSA, then RSA.
    fingerprints: [&'static str; 3],
}

/// Read on 2026-12-25 in the documentation of each site.
const SITES: [Site; 3] = [
    Site {
        name: "GitHub",
        servers: &["github.com", "ssh.github.com"],
        fingerprints: [
            "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU",
            "SHA256:p2QAMXNIC1TJYWeIOttrVc98/R1BUFWu3/LiyKgUfQM",
            "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
        ],
    },
    Site {
        name: "GitLab",
        servers: &["gitlab.com", "altssh.gitlab.com"],
        fingerprints: [
            "SHA256:eUXGGm1YGsMAS7vkcx6JOJdOGHPem5gQp4taiCfCLB8",
            "SHA256:HbW3g8zUjNSksFbqTiUWPWg2Bq1x8xdGUrliXFzSnUw",
            "SHA256:ROQFvPThGrW4RuWLoL9tq9I9zJ42fK4XywyRtbOz/EQ",
        ],
    },
    Site {
        name: "Bitbucket",
        servers: &["bitbucket.org", "ssh.bitbucket.org", "altssh.bitbucket.org"],
        fingerprints: [
            "SHA256:ybgmFkzwOSotHTHLJgHO0QN8L0xErw6vd0VhFA9m3SM",
            "SHA256:FC73VB6C4OQLSCrjEayhMp9UMxS97caD/Yyi2bhW/J0",
            "SHA256:46OSHA1Rmj8E8ERTC6xkNcmGOw9oFxYr0WF6zWW8l1E",
        ],
    },
];

impl NewServer {
    /// Compares the key with the ones that its site publishes.
    pub fn published(&self) -> Published {
        let name = self.name.strip_prefix('[').unwrap_or(&self.name);
        let name = name.split(']').next().unwrap_or(name).to_lowercase();
        let Some(site) = SITES.iter().find(|s| s.servers.contains(&name.as_str())) else {
            return Published::Unknown;
        };
        if site.fingerprints.contains(&self.fingerprint.as_str()) {
            return Published::Same(site.name);
        }
        // A site may add a type of key one day.
        match self.kind.as_str() {
            "ED25519" | "ECDSA" | "RSA" => Published::Other(site.name),
            _ => Published::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_of_a_site_is_compared_with_the_published_one() {
        let github = SITES[0].fingerprints[0];
        for (name, kind, fingerprint, expected) in [
            ("github.com", "ED25519", github, Published::Same("GitHub")),
            ("GitHub.com", "ED25519", github, Published::Same("GitHub")),
            (
                "[ssh.github.com]:443",
                "ED25519",
                github,
                Published::Same("GitHub"),
            ),
            ("gitlab.com", "ED25519", github, Published::Other("GitLab")),
            ("github.com", "NEW", "SHA256:new", Published::Unknown),
            ("github.com.evil.test", "RSA", github, Published::Unknown),
        ] {
            let server = NewServer {
                name: name.into(),
                place: "192.0.2.1".into(),
                kind: kind.into(),
                fingerprint: fingerprint.into(),
                has_other_key: false,
            };
            assert_eq!(server.published(), expected, "{name} {kind}");
        }
    }
}
