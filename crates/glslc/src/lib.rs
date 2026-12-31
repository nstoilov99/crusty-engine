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
    let output = run(&[path, "-o".as_ref(), "-".as_ref()]).map_err(error)?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        return Err(first_error(&text).unwrap_or_else(|| error(text.trim().to_string())));
    }
    let (words, rest) = output.stdout.as_chunks::<4>();
    if words.is_empty() || !rest.is_empty() {
        return Err(error("glslc wrote no SPIR-V".to_string()));
    }
    Ok(words.iter().map(|word| u32::from_le_bytes(*word)).collect())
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

        std::fs::remove_dir_all(dir).expect("removed");
        let error = compile(&shader).expect_err("no such file");
        assert!(error.message.contains("main.frag"), "{error}");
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
