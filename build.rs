fn main() {
    println!("cargo:rerun-if-changed=vendor/miniaudio/miniaudio.h");
    println!("cargo:rerun-if-changed=src/playback/audio.c");
    cc::Build::new()
        .include("vendor/miniaudio")
        .file("src/playback/audio.c")
        .flag_if_supported("-Wno-unused-function")
        .compile("ptvr_audio");
}
