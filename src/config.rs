//! User settings: `%APPDATA%\fast-audio-driver.ini`, lines of `key=value`.
//! `FASTAUDIO_<KEY>` environment variables override the file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    /// Poll the hardware continuously: lowest latency, but uses one CPU core while streaming.
    pub fast: bool,
    /// Preferred buffer size offered to the host, in frames.
    pub buffer: i32,
}
fn parse(text: &str, env: impl Fn(&str) -> Option<String>) -> Config {
    let get = |k: &str| env(k).or_else(|| text.lines().filter_map(|l| l.split_once('=')).find(|(a, _)| a.trim().eq_ignore_ascii_case(k)).map(|(_, v)| v.trim().to_string()));
    Config {
        fast: get("mode").is_some_and(|v| v.eq_ignore_ascii_case("fast")),
        buffer: get("buffer").and_then(|v| v.parse::<i32>().ok()).filter(|b| (32..=2048).contains(b) && b % 16 == 0).unwrap_or(64),
    }
}
pub fn load() -> Config {
    let text = std::env::var_os("APPDATA").and_then(|d| std::fs::read_to_string(std::path::Path::new(&d).join("fast-audio-driver.ini")).ok()).unwrap_or_default();
    parse(&text, |k| std::env::var(format!("FASTAUDIO_{}", k.to_uppercase())).ok())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_env_and_bad_values() {
        let none = |_: &str| None;
        assert_eq!(parse("", none), Config { fast: false, buffer: 64 });
        assert_eq!(parse("Mode = fast\r\nbuffer=48\r\n", none), Config { fast: true, buffer: 48 });
        assert_eq!(parse("buffer=50", none).buffer, 64);
        assert!(!parse("mode=fast", |k| (k == "mode").then(|| "balanced".into())).fast);
    }
}
