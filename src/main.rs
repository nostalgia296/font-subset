use anyhow::{Context, Result};
use clap::Parser;
use fontcull::{compress_to_woff2, decompress_font, subset_font_data, FontFormat};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// 字体子集化工具：扫描目录中的文本文件，提取所有唯一字符，然后生成只包含这些字符的子集字体。
#[derive(Parser, Debug)]
#[command(name = "font-subset")]
#[command(version = "0.1.0")]
#[command(about = "从目录文本中提取字符并生成子集字体")]
struct Cli {
    /// 要扫描的一个或多个目录
    #[arg(required = true)]
    dirs: Vec<PathBuf>,

    /// 输入字体文件路径
    #[arg(short, long, required = true)]
    font: PathBuf,

    /// 输出子集字体文件路径
    #[arg(short, long, required = true)]
    output: PathBuf,

    /// 只扫描指定扩展名的文件（可多次指定，如 -e txt -e md）
    #[arg(short, long)]
    ext: Vec<String>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // 验证目录和字体文件
    for dir in &cli.dirs {
        if !dir.is_dir() {
            anyhow::bail!("不是有效的目录: {}", dir.display());
        }
    }
    if !cli.font.is_file() {
        anyhow::bail!("字体文件不存在: {}", cli.font.display());
    }

    // 扫描目录并收集所有唯一字符
    let mut unique_chars: BTreeSet<char> = BTreeSet::new();
    let mut file_count = 0usize;
    let mut total_bytes = 0usize;

    for dir in &cli.dirs {
        for entry in WalkDir::new(dir)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
        {
            let path = entry.path();

            // 扩展名过滤
            if !cli.ext.is_empty() {
                let ext_match = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| cli.ext.iter().any(|f| f.eq_ignore_ascii_case(e)))
                    .unwrap_or(false);
                if !ext_match {
                    continue;
                }
            }

            match collect_chars_from_file(path, &mut unique_chars) {
                Ok(bytes) => {
                    file_count += 1;
                    total_bytes += bytes;
                }
                Err(e) => {
                    eprintln!("警告: 无法读取文件 {}: {}", path.display(), e);
                }
            }
        }
    }

    println!(
        "扫描完成: {} 个文件, {} 字节文本, {} 个唯一字符",
        file_count,
        total_bytes,
        unique_chars.len()
    );

    if unique_chars.is_empty() {
        anyhow::bail!("未找到任何文本字符，无法生成子集字体");
    }

    // 读取字体文件并解码为可子集化的字体数据
    let raw_font_data = fs::read(&cli.font)
        .with_context(|| format!("读取字体文件失败: {}", cli.font.display()))?;

    let font_format = FontFormat::detect(&raw_font_data);
    if matches!(font_format, FontFormat::Woff) {
        anyhow::bail!(
            "WOFF1 字体不受支持，请先将 {} 转换为 WOFF2/TTF/OTF 后重试",
            cli.font.display()
        );
    }

    let font_for_subset = match decompress_font(&raw_font_data) {
        Ok(decoded) => decoded,
        Err(e) => {
            eprintln!(
                "警告: 字体解码失败 ({}), 尝试作为原始 SFNT 字体加载...",
                e
            );
            raw_font_data.clone()
        }
    };

    println!(
        "原始字体大小: {} 字节 (格式: {})",
        raw_font_data.len(),
        format_font_format(font_format)
    );

    // 子集化
    let subset_sfnt = subset_font_data(&font_for_subset, &unique_chars_to_hashset(&unique_chars), &[])
        .map_err(|e| anyhow::anyhow!("子集化失败: {e}"))?;

    // 根据输出后缀选择格式
    let subset_data = match output_extension(&cli.output) {
        Some(ext) if ext.eq_ignore_ascii_case("woff2") => {
            compress_to_woff2(&subset_sfnt).map_err(|e| anyhow::anyhow!("WOFF2 压缩失败: {e}"))?
        }
        _ => subset_sfnt,
    };

    // 写入输出
    fs::write(&cli.output, &subset_data)
        .with_context(|| format!("写入输出字体失败: {}", cli.output.display()))?;

    println!(
        "子集字体已生成: {} ({} 字节, 缩减 {:.1}%)",
        cli.output.display(),
        subset_data.len(),
        (1.0 - subset_data.len() as f64 / font_for_subset.len() as f64) * 100.0
    );

    Ok(())
}

/// 从单个文件中读取文本并收集字符。
/// 返回读取的字节数。
fn collect_chars_from_file(path: &Path, set: &mut BTreeSet<char>) -> Result<usize> {
    let content = fs::read_to_string(path)
        .with_context(|| format!("读取文件失败: {}", path.display()))?;
    let bytes = content.len();
    for ch in content.chars() {
        set.insert(ch);
    }
    Ok(bytes)
}

fn format_font_format(format: FontFormat) -> &'static str {
    match format {
        FontFormat::Ttf => "TTF",
        FontFormat::Otf => "OTF",
        FontFormat::Woff => "WOFF1",
        FontFormat::Woff2 => "WOFF2",
        FontFormat::Unknown => "未知",
    }
}

fn unique_chars_to_hashset(chars: &BTreeSet<char>) -> HashSet<char> {
    chars.iter().copied().collect()
}

fn output_extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
}
