//! M0 spike: WebDAV semantics probe (reqwest-based, the stack M1 will use).
//!
//! usage: webdav_probe <base_url> <user> <password>
//!
//! Questions answered:
//!   1. Does the server speak WebDAV (OPTIONS/Dav header)?
//!   2. PUT create, PROPFIND Depth:1 listing, MKCOL, DELETE.
//!   3. Range GET  -> download resume possible? (206 + Content-Range)
//!   4. Range PUT  -> upload resume possible? (expected: no / ignored)

use anyhow::Result;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: webdav_probe <base_url> <user> <password>");
        std::process::exit(2);
    }
    let base = args[1].trim_end_matches('/').to_string();
    let user = args[2].clone();
    let pass = args[3].clone();
    let client = reqwest::Client::builder().build()?;

    let mut core_fail = 0usize;
    let mut core_ok = 0usize;

    let mut core = |name: &str, ok: bool, detail: String| {
        if ok {
            core_ok += 1;
        } else {
            core_fail += 1;
        }
        println!(
            "{:<44} {:<4} {}",
            name,
            if ok { "PASS" } else { "FAIL" },
            detail
        );
    };

    // 1. OPTIONS
    let r = client
        .request(reqwest::Method::from_bytes(b"OPTIONS")?, format!("{base}/"))
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let dav = r
        .headers()
        .get("dav")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("-")
        .to_string();
    core(
        "OPTIONS / (WebDAV advertised)",
        r.status().is_success(),
        format!("status {} Dav: {dav}", r.status()),
    );

    // 2. MKCOL root collection first: rclone does NOT auto-create parent
    //    collections on PUT (returns 409). M1 clients must MKCOL parents.
    let r = client
        .request(
            reqwest::Method::from_bytes(b"MKCOL")?,
            format!("{base}/skiff-probe"),
        )
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let st = r.status();
    core(
        "MKCOL /skiff-probe (parent collection)",
        st.as_u16() == 201,
        format!("status {st}"),
    );

    // 3. PUT create
    let r = client
        .put(format!("{base}/skiff-probe/hello.txt"))
        .body("hello skiff webdav\n")
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let st = r.status();
    core(
        "PUT hello.txt",
        st.as_u16() == 201 || st.as_u16() == 204,
        format!("status {st}"),
    );

    // 3. PROPFIND Depth: 1
    let propfind_body = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<d:propfind xmlns:d="DAV:"><d:prop><d:displayname/><d:getcontentlength/><d:resourcetype/></d:prop></d:propfind>"#
    );
    let r = client
        .request(
            reqwest::Method::from_bytes(b"PROPFIND")?,
            format!("{base}/skiff-probe/"),
        )
        .header("Depth", "1")
        .body(propfind_body.to_string())
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let st = r.status();
    let text = r.text().await.unwrap_or_default();
    core(
        "PROPFIND /skiff-probe/ Depth:1",
        st.as_u16() == 207 && text.contains("hello.txt"),
        format!(
            "status {st}, lists hello.txt: {}",
            text.contains("hello.txt")
        ),
    );

    // 4. GET full
    let r = client
        .get(format!("{base}/skiff-probe/hello.txt"))
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let get_status = r.status();
    let body = r.text().await.unwrap_or_default();
    let body_ok = body.trim() == "hello skiff webdav";
    core(
        "GET hello.txt (full)",
        get_status.is_success() && body_ok,
        format!("status {get_status}, body ok: {body_ok}"),
    );

    // 5. Range GET -> download resume?
    let r = client
        .get(format!("{base}/skiff-probe/hello.txt"))
        .header("Range", "bytes=6-10")
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let status = r.status();
    let content_range = r
        .headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("-")
        .to_string();
    let body = r.text().await.unwrap_or_default();
    let resume_dl = status.as_u16() == 206 && body == "skiff";
    println!(
        "     Range GET bytes=6-10 -> status {status}, Content-Range: {content_range}, body {body:?} => download resume {}",
        if resume_dl { "SUPPORTED" } else { "NOT supported" }
    );

    // 6. Range PUT -> upload resume? (expected: unsupported/ignored)
    let r = client
        .put(format!("{base}/skiff-probe/resume.bin"))
        .body("A".repeat(20))
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let seed_status = r.status();
    let r = client
        .put(format!("{base}/skiff-probe/resume.bin"))
        .header("Content-Range", "bytes 10-19/20")
        .body("B".repeat(10))
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let put_status = r.status();
    let r = client
        .get(format!("{base}/skiff-probe/resume.bin"))
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let got = r.text().await.unwrap_or_default();
    println!(
        "     seed PUT -> {seed_status}; partial PUT (Content-Range bytes 10-19) -> {put_status}; file now {got:?}"
    );
    println!(
        "     => upload resume: {}",
        if got == "A".repeat(10) + &"B".repeat(10) {
            "APPEND-style supported"
        } else if put_status.as_u16() >= 400 {
            "REJECTED (expected)"
        } else {
            "IGNORED (server treated it as plain PUT)"
        }
    );

    // 7. MKCOL
    let r = client
        .request(
            reqwest::Method::from_bytes(b"MKCOL")?,
            format!("{base}/skiff-probe/dir"),
        )
        .basic_auth(&user, Some(&pass))
        .send()
        .await?;
    let st = r.status();
    core("MKCOL dir", st.as_u16() == 201, format!("status {st}"));

    // 8. DELETEs
    for (name, path) in [
        ("DELETE hello.txt", "/skiff-probe/hello.txt"),
        ("DELETE resume.bin", "/skiff-probe/resume.bin"),
        ("DELETE dir", "/skiff-probe/dir"),
        ("DELETE root", "/skiff-probe"),
    ] {
        let r = client
            .request(
                reqwest::Method::from_bytes(b"DELETE")?,
                format!("{base}{path}"),
            )
            .basic_auth(&user, Some(&pass))
            .send()
            .await?;
        let st = r.status();
        core(
            name,
            st.as_u16() == 204 || st.as_u16() == 200,
            format!("status {st}"),
        );
    }

    println!("\ncore ops: {core_ok} passed, {core_fail} failed");
    if core_fail > 0 {
        std::process::exit(1);
    }
    Ok(())
}
