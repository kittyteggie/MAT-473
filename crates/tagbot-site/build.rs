//! web/server.py: huella de los recursos y compresión previa para todas las peticiones.
use flate2::{
    Compression,
    write::{GzEncoder, ZlibEncoder},
};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};
fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=static");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR de Cargo"));
    let mut files = fs::read_dir("static")?
        .map(|e| e.map(|x| x.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    files.sort();
    let versioned = |s: &str| {
        matches!(
            s.rsplit('.').next(),
            Some("js" | "css" | "html" | "svg" | "webmanifest")
        )
    };
    let mut hash = Sha256::new();
    for name in files.iter().filter(|x| versioned(x)) {
        hash.update(name);
        hash.update(fs::read(format!("static/{name}"))?);
    }
    let version = &hex::encode(hash.finalize())[..12];
    println!("cargo:rustc-env=SITE_VERSION={version}");
    let mut code = "fn asset(name:&str)->Option<Asset>{Some(match name {".to_owned();
    for name in files
        .into_iter()
        .chain(["/index.html".into(), "/sw.js".into()])
    {
        let path = name.trim_start_matches('/');
        let mut data = fs::read(format!("static/{path}"))?;
        let mut mime = match path.rsplit('.').next().unwrap_or_default() {
            "js" => "text/javascript",
            "css" => "text/css",
            "svg" => "image/svg+xml",
            "html" => "text/html",
            "woff2" => "font/woff2",
            "webmanifest" => "application/manifest+json",
            "png" => "image/png",
            "txt" => "text/plain",
            _ => "application/octet-stream",
        }
        .to_owned();
        let file = if name.starts_with('/') {
            data = String::from_utf8_lossy(&data)
                .replace("__V__", version)
                .into_bytes();
            mime.push_str("; charset=utf-8");
            format!("template-{path}")
        } else {
            path.into()
        };
        fs::write(out.join(&file), &data)?;
        let etag = hex::encode(Sha256::digest(&data));
        let compressed = if versioned(&name) {
            let mut gzip = GzEncoder::new(Vec::new(), Compression::best());
            gzip.write_all(&data)?;
            fs::write(out.join(format!("{file}.gz")), gzip.finish()?)?;
            let mut deflate = ZlibEncoder::new(Vec::new(), Compression::best());
            deflate.write_all(&data)?;
            fs::write(out.join(format!("{file}.zz")), deflate.finish()?)?;
            format!(
                r#"Some(include_bytes!("{file}.gz")),deflate:Some(include_bytes!("{file}.zz"))"#
            )
        } else {
            "None,deflate:None".into()
        };
        code += &format!(
            "{name:?}=>Asset{{data:include_bytes!(\"{file}\"),gzip:{compressed},mime:{mime:?},etag:\"\\\"{etag}\\\"\"}},"
        );
    }
    code += "_=>return None})}";
    fs::write(out.join("assets.rs"), code)
}
