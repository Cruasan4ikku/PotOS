use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=smoke/c_runtime_smoke.c");
    println!("cargo:rerun-if-changed=smoke/math_smoke.c");
    println!("cargo:rerun-if-changed=smoke/stdio_smoke.c");
    println!("cargo:rerun-if-changed=src/runtime/os_wad_file.c");
    println!("cargo:rerun-if-changed=src/doom/os_doom_wad_file.c");
    println!("cargo:rerun-if-changed=src/doom/os_doom_sound.c");
    println!("cargo:rerun-if-changed=src/runtime/os_stdio.c");
    println!("cargo:rerun-if-changed=src/runtime/os_format.c");
    println!("cargo:rerun-if-changed=src/runtime/os_math.c");
    println!("cargo:rerun-if-changed=src/runtime/os_posix.c");
    println!("cargo:rerun-if-changed=include/os_file.h");
    println!("cargo:rerun-if-changed=include/os_wad_file.h");
    println!("cargo:rerun-if-changed=include/stdio.h");
    println!("cargo:rerun-if-changed=include/ctype.h");
    println!("cargo:rerun-if-changed=include/assert.h");
    println!("cargo:rerun-if-changed=include/math.h");
    println!("cargo:rerun-if-changed=include/errno.h");
    println!("cargo:rerun-if-changed=include/fcntl.h");
    println!("cargo:rerun-if-changed=include/unistd.h");
    println!("cargo:rerun-if-changed=include/sys/stat.h");
    println!("cargo:rerun-if-changed=include/sys/types.h");
    println!("cargo:rerun-if-changed=include/os_errno.h");
    println!("cargo:rerun-if-changed=src/c_stdio.rs");
    println!("cargo:rerun-if-changed=include/stdlib.h");
    println!("cargo:rerun-if-changed=include/string.h");
    println!("cargo:rerun-if-changed=include/strings.h");
    println!("cargo:rerun-if-changed=../third_party/doomgeneric/doomgeneric/w_file.h");
    println!("cargo:rerun-if-changed=../third_party/doomgeneric/doomgeneric/doomtype.h");
    println!("cargo:rerun-if-changed=../third_party/doomgeneric/doomgeneric/Makefile");
    println!("cargo:rerun-if-env-changed=CLANG");

    let build_c_runtime = env::var_os("CARGO_FEATURE_C_RUNTIME_SMOKE").is_some();
    let build_doom = env::var_os("CARGO_FEATURE_DOOM_ENGINE").is_some();
    if !build_c_runtime && !build_doom {
        return;
    }

    let target = env::var("TARGET").expect("Cargo did not provide the target triple");
    if target != "x86_64-unknown-none" {
        panic!("C runtime and Doom builds require x86_64-unknown-none, got {target}");
    }

    let manifest_dir = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR").expect("Cargo did not provide the manifest directory"),
    );
    let output_dir = PathBuf::from(
        env::var_os("OUT_DIR").expect("Cargo did not provide the build output directory"),
    );
    let compiler = clang_path();
    if build_c_runtime {
        let sources = [
            "smoke/c_runtime_smoke.c",
            "smoke/math_smoke.c",
            "smoke/stdio_smoke.c",
            "src/runtime/os_wad_file.c",
            "src/doom/os_doom_wad_file.c",
            "src/runtime/os_stdio.c",
            "src/runtime/os_format.c",
            "src/runtime/os_math.c",
            "src/runtime/os_posix.c",
        ];
        for source_name in sources {
            compile_and_link(
                &compiler,
                &manifest_dir,
                &output_dir,
                &manifest_dir.join(source_name),
                source_name,
                "hello-cruntime",
                false,
            );
        }
    }

    if build_doom {
        let doom_dir = manifest_dir.join("../third_party/doomgeneric/doomgeneric");
        let makefile_path = doom_dir.join("Makefile");
        let makefile = fs::read_to_string(&makefile_path)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", makefile_path.display()));
        let source_list = makefile
            .lines()
            .find_map(|line| line.strip_prefix("SRC_DOOM = "))
            .unwrap_or_else(|| panic!("{} has no SRC_DOOM list", makefile_path.display()));
        let doom_sources = source_list
            .split_whitespace()
            .filter(|name| name.ends_with(".o"))
            .filter(|name| !matches!(*name, "doomgeneric_xlib.o" | "w_file_stdc.o"))
            .map(|name| name.trim_end_matches(".o").to_owned() + ".c");

        for source_name in doom_sources {
            let source = doom_dir.join(&source_name);
            println!("cargo:rerun-if-changed={}", source.display());
            compile_and_link(
                &compiler,
                &manifest_dir,
                &output_dir,
                &source,
                &format!("doom-{source_name}"),
                "hello-doom",
                true,
            );
        }

        compile_and_link(
            &compiler,
            &manifest_dir,
            &output_dir,
            &manifest_dir.join("src/doom/os_doom_sound.c"),
            "os-doom-sound",
            "hello-doom",
            true,
        );

        for (source_name, object_name) in [
            ("src/runtime/os_wad_file.c", "runtime-os_wad_file.c"),
            ("src/doom/os_doom_wad_file.c", "runtime-os_doom_wad_file.c"),
            ("src/runtime/os_stdio.c", "runtime-os_stdio.c"),
            ("src/runtime/os_format.c", "runtime-os_format.c"),
            ("src/runtime/os_math.c", "runtime-os_math.c"),
            ("src/runtime/os_posix.c", "runtime-os_posix.c"),
        ] {
            compile_and_link(
                &compiler,
                &manifest_dir,
                &output_dir,
                &manifest_dir.join(source_name),
                object_name,
                "hello-doom",
                false,
            );
        }
    }
}

fn compile_and_link(
    compiler: &std::path::Path,
    manifest_dir: &std::path::Path,
    output_dir: &std::path::Path,
    source: &std::path::Path,
    object_name: &str,
    binary_name: &str,
    doom_source: bool,
) {
    let object = output_dir.join(format!(
        "{}.o",
        PathBuf::from(object_name)
            .file_stem()
            .expect("C source must have a file name")
            .to_string_lossy()
    ));
    let mut command = Command::new(compiler);
    command.arg("--target=x86_64-unknown-none-elf").args([
        "-ffreestanding",
        "-fno-builtin",
        "-fno-stack-protector",
        "-mno-red-zone",
        "-mno-mmx",
        "-O2",
        "-c",
    ]);
    if doom_source {
        command.args([
            "-msse2",
            "-DNORMALUNIX",
            "-DLINUX",
            "-DSNDSERV",
            "-D_DEFAULT_SOURCE",
            "-DFEATURE_SOUND",
            "-DDOOMGENERIC_RESX=640",
            "-DDOOMGENERIC_RESY=400",
        ]);
        if source.file_name().and_then(|name| name.to_str()) == Some("i_sound.c") {
            // This source's SDL_mixer include is unused by our sound module.
            command.arg("-D__DJGPP__");
        }
    } else if matches!(
        source.file_name().and_then(|name| name.to_str()),
        Some("math_smoke.c" | "os_math.c")
    ) {
        command.arg("-msse2");
    } else {
        command.args(["-mno-sse", "-mno-sse2"]);
    }
    let doom_dir = manifest_dir.join("../third_party/doomgeneric/doomgeneric");
    let status = command
        .arg("-I")
        .arg(manifest_dir.join("include"))
        .arg("-I")
        .arg(&doom_dir)
        .arg("-o")
        .arg(&object)
        .arg(source)
        .status()
        .unwrap_or_else(|error| panic!("could not start Clang at {}: {error}", compiler.display()));
    if !status.success() {
        panic!("Clang failed to compile {}", source.display());
    }

    println!(
        "cargo:rustc-link-arg-bin={binary_name}={}",
        object.display()
    );
}

fn clang_path() -> PathBuf {
    if let Some(path) = env::var_os("CLANG") {
        return PathBuf::from(path);
    }

    if let Some(program_files) = env::var_os("ProgramFiles") {
        let installed_clang = PathBuf::from(program_files).join("LLVM\\bin\\clang.exe");
        if installed_clang.is_file() {
            return installed_clang;
        }
    }

    PathBuf::from("clang")
}
