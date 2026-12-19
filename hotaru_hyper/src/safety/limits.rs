use core::time::Duration;

const DEFAULT_MAX_BODY_SIZE: usize = 2 * 1024 * 1024;
const DEFAULT_MAX_HEADERS: usize = 100;
const DEFAULT_MAX_HEADER_SIZE: usize = 32 * 1024;
const DEFAULT_HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_BODY_READ_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_KEEP_ALIVE: bool = true;

/// Limits and connection behaviour for the Hyper-backed protocols.
///
/// Each field tracks whether it was explicitly set so route-level values can
/// overlay the protocol baseline without resetting unrelated limits.
#[derive(Debug, Clone, Default)]
pub struct HyperSafety {
    max_body_size: Option<usize>,
    max_headers: Option<usize>,
    max_header_size: Option<usize>,
    header_read_timeout: Option<Duration>,
    body_read_timeout: Option<Duration>,
    keep_alive: Option<bool>,
}

impl HyperSafety {
    pub fn new() -> Self {
        Self::default()
    }

    /// Maximum total time to buffer a request body. Defaults to 30 seconds.
    pub fn body_read_timeout(&self) -> Duration {
        self.body_read_timeout.unwrap_or(DEFAULT_BODY_READ_TIMEOUT)
    }

    pub fn with_body_read_timeout(mut self, value: Duration) -> Self {
        self.body_read_timeout = Some(value);
        self
    }

    pub fn max_body_size(&self) -> usize {
        self.max_body_size.unwrap_or(DEFAULT_MAX_BODY_SIZE)
    }

    pub fn max_headers(&self) -> usize {
        self.max_headers.unwrap_or(DEFAULT_MAX_HEADERS)
    }

    pub fn max_header_size(&self) -> usize {
        self.max_header_size.unwrap_or(DEFAULT_MAX_HEADER_SIZE)
    }

    pub fn header_read_timeout(&self) -> Duration {
        self.header_read_timeout
            .unwrap_or(DEFAULT_HEADER_READ_TIMEOUT)
    }

    pub fn keep_alive(&self) -> bool {
        self.keep_alive.unwrap_or(DEFAULT_KEEP_ALIVE)
    }

    pub fn with_max_body_size(mut self, value: usize) -> Self {
        self.max_body_size = Some(value);
        self
    }

    pub fn with_max_headers(mut self, value: usize) -> Self {
        self.max_headers = Some(value);
        self
    }

    pub fn with_max_header_size(mut self, value: usize) -> Self {
        self.max_header_size = Some(value);
        self
    }

    pub fn with_header_read_timeout(mut self, value: Duration) -> Self {
        self.header_read_timeout = Some(value);
        self
    }

    pub fn with_keep_alive(mut self, value: bool) -> Self {
        self.keep_alive = Some(value);
        self
    }

    /// Merge explicit settings while constructing a listener configuration.
    pub fn update(&mut self, source: &Self) {
        self.apply_route(source);
        self.max_headers = source.max_headers.or(self.max_headers);
        self.max_header_size = source.max_header_size.or(self.max_header_size);
        self.header_read_timeout = source.header_read_timeout.or(self.header_read_timeout);
        self.keep_alive = source.keep_alive.or(self.keep_alive);
    }

    /// Connection settings have already taken effect by the time a route matches.
    pub(crate) fn apply_route(&mut self, source: &Self) {
        self.max_body_size = source.max_body_size.or(self.max_body_size);
        self.body_read_timeout = source.body_read_timeout.or(self.body_read_timeout);
    }
}

/// Backward-compatible name retained for the prototype API.
pub type HyperHttpConfig = HyperSafety;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_only_override_explicit_body_settings() {
        let mut config = HyperSafety::new()
            .with_max_headers(5)
            .with_keep_alive(false)
            .with_body_read_timeout(Duration::from_secs(2));
        config.apply_route(
            &HyperSafety::new()
                .with_max_body_size(8)
                .with_max_headers(50)
                .with_keep_alive(true),
        );
        assert_eq!(config.max_body_size(), 8);
        assert_eq!(config.body_read_timeout(), Duration::from_secs(2));
        assert_eq!(config.max_headers(), 5);
        assert!(!config.keep_alive());
    }
}
