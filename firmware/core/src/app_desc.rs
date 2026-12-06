//! The app description at the start of the image (`esp_app_desc_t`), which
//! the boot log, `espflash` and update tools read the version from.
//!
//! ESP-IDF's default takes its version from `git describe` when ESP-IDF
//! itself is built. That build is cached, so the version goes stale and
//! names whatever tag git found then (0.2.0 images said `v0.1.0-…`). This
//! one carries [`ui::VERSION`], the version the web app and API report.

use esp_idf_svc::sys;

/// Takes the place of ESP-IDF's weak `esp_app_desc`. The other fields are
/// what ESP-IDF 5.5 puts there, without the build time. An ESP-IDF that
/// changes the structure fails to compile here.
#[expect(
    unsafe_code,
    reason = "ESP-IDF finds the description by its symbol name and section"
)]
#[unsafe(export_name = "esp_app_desc")]
#[unsafe(link_section = ".rodata_desc")]
#[used]
static APP_DESC: sys::esp_app_desc_t = sys::esp_app_desc_t {
    magic_word: sys::ESP_APP_DESC_MAGIC_WORD,
    // Anti-rollback is off.
    secure_version: 0,
    reserv1: [0; 2],
    version: c_string(ui::VERSION),
    project_name: c_string("herald"),
    time: [0; 16],
    date: [0; 16],
    idf_ver: c_string(const_format::formatcp!(
        "v{}.{}.{}",
        sys::ESP_IDF_VERSION_MAJOR,
        sys::ESP_IDF_VERSION_MINOR,
        sys::ESP_IDF_VERSION_PATCH
    )),
    // Filled in by espflash when it makes the image.
    app_elf_sha256: [0; 32],
    // The bootloader refuses an image made for other chip revisions.
    min_efuse_blk_rev_full: sys::CONFIG_ESP_EFUSE_BLOCK_REV_MIN_FULL as u16,
    max_efuse_blk_rev_full: sys::CONFIG_ESP_EFUSE_BLOCK_REV_MAX_FULL as u16,
    mmu_page_size: sys::CONFIG_MMU_PAGE_SIZE.ilog2() as u8,
    reserv3: [0; 3],
    reserv2: [0; 18],
};

/// `s` as a zero-terminated C string in a field of `N` bytes (`char` is
/// unsigned on the ESP32 chips). Fails the build if it does not fit.
const fn c_string<const N: usize>(s: &str) -> [u8; N] {
    let bytes = s.as_bytes();
    assert!(bytes.len() < N, "too long for its field in esp_app_desc_t");
    let mut out = [0; N];
    let mut i = 0;
    while i < bytes.len() {
        out[i] = bytes[i];
        i += 1;
    }
    out
}
