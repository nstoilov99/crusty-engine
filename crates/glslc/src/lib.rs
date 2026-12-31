//! Compiles GLSL to SPIR-V with the `glslc` that is installed, for
//! `cargo xtask shaders` and the editor's hot reload. Both pass the same
//! arguments, so they get the same code.

use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// What the first line of `glslc --version` starts with where the committed
/// SPIR-V is made: Ubuntu 24.04. Another version writes other code.
pub const PINNED: &str = "shaderc 2023.8";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderError {
    /// The file with the mistake, which can be one that the shader includes.
    pub path: PathBuf,
    pub line: Option<u32>,
    pub message: String,
}

impl fmt::Display for ShaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}: {}", self.path.display(), self.message),
            None => write!(f, "{}: {}", self.path.display(), self.message),
        }
    }
}

impl std::error::Error for ShaderError {}

/// The first line of `glslc --version`.
pub fn version() -> Result<String, String> {
    let output = run(&["--version".as_ref()])?;
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text.lines().next().unwrap_or_default().trim().to_string())
}

/// Compiles a `.vert`, `.frag` or `.comp` file: its stage is its extension.
pub fn compile(path: &Path) -> Result<Vec<u32>, ShaderError> {
    let error = |message: String| ShaderError {
        path: path.to_path_buf(),
        line: None,
        message,
    };
    // `glslc` would go round until the memory is full.
    check_includes(path, &mut Vec::new())?;
    let output = run(&[path, "-o".as_ref(), "-".as_ref()]).map_err(error)?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        let whole = || error(format!("glslc: {}: {}", output.status, text.trim()));
        return Err(first_error(&text).unwrap_or_else(whole));
    }
    let (words, rest) = output.stdout.as_chunks::<4>();
    if words.is_empty() || !rest.is_empty() {
        return Err(error("glslc wrote no SPIR-V".to_string()));
    }
    Ok(words.iter().map(|word| u32::from_le_bytes(*word)).collect())
}

/// What the file includes, with the line of each. It knows an `#include` that
/// stands at the beginning of its line, as all in the shaders do. Empty if it cannot be read:
/// the compiler reports that.
pub fn includes(path: &Path) -> Vec<(u32, PathBuf)> {
    let source = std::fs::read_to_string(path).unwrap_or_default();
    let include = |line: &str| {
        let directive = line.trim_start().strip_prefix('#')?.trim_start();
        let name = directive.strip_prefix("include")?.split('"').nth(1)?;
        Some(path.with_file_name(name))
    };
    let lines = (1..).zip(source.lines());
    lines
        .filter_map(|(number, line)| Some((number, include(line)?)))
        .collect()
}

/// Refuses a file that comes to include itself. `open` has those that lead to it.
fn check_includes(path: &Path, open: &mut Vec<PathBuf>) -> Result<(), ShaderError> {
    let Ok(file) = path.canonicalize() else {
        return Ok(());
    };
    open.push(file);
    for (line, included) in includes(path) {
        if included
            .canonicalize()
            .is_ok_and(|file| open.contains(&file))
        {
            return Err(ShaderError {
                path: path.to_path_buf(),
                line: Some(line),
                message: format!("{} comes to include itself", included.display()),
            });
        }
        check_includes(&included, open)?;
    }
    open.pop();
    Ok(())
}

/// Tells one content of a source from another (FNV-1a), whatever its line
/// endings are.
pub fn fingerprint(source: &str) -> String {
    let bytes = source.lines().flat_map(|line| line.bytes().chain(*b"\n"));
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// Whether a test can compile. Without `glslc` it skips, as one that needs a
/// Vulkan device does, and fails where the gate sets the variable.
pub fn for_tests() -> bool {
    let version = version();
    let required = std::env::var_os("CRUSTY_REQUIRE_GPU_TESTS").is_some();
    assert!(version.is_ok() || !required, "{version:?}");
    version.is_ok()
}

/// Runs the `glslc` on the `PATH`, or else that of the Vulkan SDK, whose
/// installer says where it is in `VULKAN_SDK`.
fn run(args: &[&Path]) -> Result<Output, String> {
    let sdk = std::env::var_os("VULKAN_SDK").map(PathBuf::from);
    let sdk = sdk.map(|sdk| {
        sdk.join(if cfg!(windows) { "Bin" } else { "bin" })
            .join("glslc")
    });
    for program in [Some(PathBuf::from("glslc")), sdk].into_iter().flatten() {
        match Command::new(&program).args(args).output() {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            result => return result.map_err(|e| format!("{}: {e}", program.display())),
        }
    }
    Err(
        "glslc, which compiles shaders, is not installed. It comes with the Vulkan SDK \
         (https://vulkan.lunarg.com) and with Ubuntu's package `glslc`"
            .to_string(),
    )
}

/// The first line of the form `file:line: error: message`.
fn first_error(text: &str) -> Option<ShaderError> {
    text.lines().find_map(|text| {
        let (place, message) = text.split_once(": error: ")?;
        // From the right: a path on Windows has a `:` of its own.
        let (path, line) = place.rsplit_once(':')?;
        Some(ShaderError {
            path: path.into(),
            line: Some(line.parse().ok()?),
            message: message.trim().to_string(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_is_named_with_its_file_and_line_and_can_be_corrected() {
        if !for_tests() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("crusty_glslc_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let (shader, included) = (dir.join("main.frag"), dir.join("color.glsl"));
        let source = "#version 460\n#include \"color.glsl\"\nlayout(location = 0) out vec4 o;\n\
                      void main() { o = color(); }\n";
        std::fs::write(&shader, source).expect("written");

        std::fs::write(&included, "\nvec4 color() { return vec4(1.0 }\n").expect("written");
        let error = compile(&shader).expect_err("a mistake in the included file");
        assert_eq!(error.path.file_name(), included.file_name(), "{error}");
        assert_eq!(error.line, Some(2), "{error}");

        std::fs::write(&included, "\nvec4 color() { return vec4(1.0); }\n").expect("written");
        let words = compile(&shader).expect("corrected");
        assert_eq!(words[0], 0x0723_0203, "SPIR-V starts with this number");

        std::fs::write(&included, "\n #  include \"main.frag\"\n").expect("written");
        let error = compile(&shader).expect_err("it would never end");
        assert_eq!(error.path.file_name(), included.file_name(), "{error}");
        assert_eq!(error.line, Some(2), "{error}");

        std::fs::remove_dir_all(dir).expect("removed");
        let error = compile(&shader).expect_err("no such file");
        assert!(error.message.contains("main.frag"), "{error}");
    }

    #[test]
    fn a_fingerprint_is_the_same_on_windows() {
        assert_eq!(fingerprint("a\nb\n"), fingerprint("a\r\nb\r\n"));
        assert_ne!(fingerprint("a\nb\n"), fingerprint("ab\n"));
    }

    #[test]
    fn the_first_error_is_read() {
        let text = "C:\\a b\\x.glsl:7: warning: w\nC:\\a b\\x.glsl:12: error: '' :  syntax error\n\
                    1 error generated.\n";
        let error = first_error(text).expect("an error");
        assert_eq!(error.to_string(), "C:\\a b\\x.glsl:12: '' :  syntax error");
        assert_eq!(
            first_error("glslc: error: cannot open input file: 'x'"),
            None
        );
    }
}
