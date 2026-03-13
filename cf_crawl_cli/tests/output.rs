use std::fs;

use cf_crawl::{CrawlRecord, RecordStatus};
use cf_crawl_cli::output;

#[test]
fn write_records_uses_json_extension() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("records.json");
    let records = vec![CrawlRecord {
        url: "https://example.com".parse().expect("url"),
        status: RecordStatus::Completed,
        html: None,
        markdown: Some("body".to_string()),
        json: None,
        metadata: None,
    }];

    output::write_records(&records, &path).expect("write");
    let contents = fs::read_to_string(path).expect("read");
    assert!(contents.contains("\"url\": \"https://example.com/\""));
    assert!(contents.contains("\"status\": \"completed\""));
    assert!(contents.ends_with('\n'));
}

#[test]
fn write_records_uses_ndjson_by_default_in_text_mode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("records.ndjson");
    let records = vec![CrawlRecord {
        url: "https://example.com".parse().expect("url"),
        status: RecordStatus::Completed,
        html: None,
        markdown: Some("body".to_string()),
        json: None,
        metadata: None,
    }];

    output::write_records(&records, &path).expect("write");
    let contents = fs::read_to_string(path).expect("read");
    assert_eq!(
        contents,
        "{\"url\":\"https://example.com/\",\"status\":\"completed\",\"html\":null,\"markdown\":\"body\",\"json\":null,\"metadata\":null}\n"
    );
}

#[test]
fn write_records_uses_bundle_dir_for_non_json_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("bundle");
    let records = vec![CrawlRecord {
        url: "https://example.com/post".parse().expect("url"),
        status: RecordStatus::Completed,
        html: Some("<h1>hello</h1>".to_string()),
        markdown: Some("# hello".to_string()),
        json: Some(serde_json::json!({"title":"hello"})),
        metadata: None,
    }];

    output::write_records(&records, &path).expect("write");

    let index = fs::read_to_string(path.join("index.json")).expect("read index");
    let markdown =
        fs::read_to_string(path.join("0001_https_example_com_post.md")).expect("read markdown");
    let html =
        fs::read_to_string(path.join("0001_https_example_com_post.html")).expect("read html");
    let extracted = fs::read_to_string(path.join("0001_https_example_com_post.extracted.json"))
        .expect("read json");

    assert!(index.contains("\"metadata_file\": \"0001_https_example_com_post.json\""));
    assert!(index.contains("\"markdown_file\": \"0001_https_example_com_post.md\""));
    assert!(index.contains("\"html_file\": \"0001_https_example_com_post.html\""));
    assert!(index.contains("\"json_file\": \"0001_https_example_com_post.extracted.json\""));
    assert_eq!(markdown, "# hello\n");
    assert_eq!(html, "<h1>hello</h1>\n");
    assert!(extracted.contains("\"title\": \"hello\""));
}
