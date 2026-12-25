use model::{AppType, Method, ServerId};
use serde_json::{Value, from_str, json, to_value};

use crate::*;

fn arr(app: AppType) -> Arr {
    Arr::new(&ServerId("s".into()), app)
}

/// Sends `text` through `T` and back.
fn round<T: serde::de::DeserializeOwned + serde::Serialize>(text: &str) -> Value {
    to_value(from_str::<T>(text).expect("decodes")).expect("encodes")
}

#[test]
fn an_edit_returns_what_the_server_sent() {
    let text = r#"{"id":7,"title":"Dune","certification":null,"monitored":false,"tags":[],
        "newField":{"deep":[1,null,"x"]},"qualityProfileId":"4x","ratings":{"imdb":null,"new":1},
        "originalLanguage":{"id":1,"name":"English","extra":true},"status":"postponed",
        "popularity":1.5,"addOptions":null,"runtime":155}"#;
    assert_eq!(round::<Movie>(text), from_str::<Value>(text).expect("json"));
}

#[test]
fn a_cleared_field_is_sent_and_an_untouched_null_stays_null() {
    let text = r#"{"id":1,"recycleBin":"/bin","chownGroup":null}"#;
    let mut config: MediaManagementConfig = from_str(text).expect("decodes");
    config.recycle_bin.clear();
    let sent = to_value(&config).expect("encodes");
    assert_eq!(sent, json!({"id": 1, "recycleBin": "", "chownGroup": null}));

    config.chown_group = "media".into();
    config.import_extra_files = true;
    let sent = to_value(&config).expect("encodes");
    let wanted =
        json!({"id": 1, "recycleBin": "", "chownGroup": "media", "importExtraFiles": true});
    assert_eq!(sent, wanted);
}

#[test]
fn a_changed_odd_value_replaces_it() {
    let mut movie: Movie = from_str(r#"{"qualityProfileId":{"a":1}}"#).expect("decodes");
    movie.quality_profile_id = 3;
    assert_eq!(
        to_value(&movie).expect("json"),
        json!({"qualityProfileId": 3})
    );
}

#[test]
fn numbers_and_words_decode_from_neighbouring_types() {
    let text = r#"{"id":"12","sizeOnDisk":5.0,"hasFile":"True","title":300,"popularity":2,
        "monitored":1,"year":null}"#;
    let movie: Movie = from_str(text).expect("decodes");
    assert_eq!((movie.id, movie.size_on_disk, movie.year), (12, 5, 0));
    assert!(movie.has_file && movie.monitored);
    assert_eq!((movie.title.as_str(), movie.popularity), ("300", 2.0));
}

#[test]
fn a_list_skips_what_is_no_record() {
    let list: List<Tag> =
        from_str(r#"[{"id":1,"label":"a"},null,"x",7,[1],{"id":2}]"#).expect("list");
    assert_eq!((list.len(), list.skipped), (2, 4));
    assert_eq!(from_str::<List<Tag>>("[]").expect("empty").len(), 0);
    assert!(from_str::<List<Tag>>(r#"["x"]"#).is_err());
    assert!(from_str::<List<Tag>>(r#"{"error":"x"}"#).is_err());
    assert!(from_str::<List<Tag>>("null").is_err());
    assert!(from_str::<List<Tag>>(r#"{"data":null}"#).is_err());
    assert!(from_str::<List<Tag>>(r#"[{"id":1},{"id":"#).is_err());
}

#[test]
fn bazarr_lists_come_bare_and_wrapped() {
    let bare = r#"[{"name":"English","code2":"en","enabled":true}]"#;
    let wrapped = format!(r#"{{"data":{bare},"total":1}}"#);
    for text in [bare, &wrapped] {
        let list: List<bazarr::SubtitleLanguage> = from_str(text).expect("list");
        assert_eq!((list[0].code2.as_str(), list[0].enabled), ("en", true));
    }
}

#[test]
fn pages_know_whether_more_follows() {
    let page = |page: i64, total: i64| -> Page<Tag> {
        let text = format!(
            r#"{{"page":{page},"pageSize":2,"totalRecords":{total},"records":[{{"id":1}},null]}}"#
        );
        from_str(&text).expect("page")
    };
    assert!(page(1, 3).has_more());
    assert!(!page(2, 4).has_more());
    assert!(!page(1, 2).has_more());
    assert!(!page(1, 0).has_more());
    assert!(from_str::<Page<Tag>>(r#"{"page":1}"#).is_err());
}

#[test]
fn unknown_names_survive() {
    let item: QueueItem = from_str(r#"{"status":"teleporting","protocol":null}"#).expect("item");
    assert_eq!(item.status, QueueState::Unlisted("teleporting".into()));
    assert!(item.protocol.is_unset());
    let kind: EventKind = from_str(r#""GRABBED""#).expect("kind");
    assert_eq!(kind, EventKind::Grabbed);
    for name in ["webrip", "webRip"] {
        assert_eq!(QualitySource::from(name).as_str(), name);
    }
}

#[test]
fn dates_in_every_form() {
    let day = 1_798_156_800;
    for (text, wanted) in [
        ("2026-12-25", Some(day)),
        ("2026-12-25T10:00:00Z", Some(day + 36000)),
        ("2026-12-25T10:00:00.1234567Z", Some(day + 36000)),
        ("2026-12-25T10:00:00+01:00", Some(day + 32400)),
        ("2026-12-25T10:00:00-0530", Some(day + 36000 + 19800)),
        ("2026-12-25 10:00", Some(day + 36000)),
        ("12/25/26 10:00:00", Some(day + 36000)),
        ("1798156800", Some(day)),
        ("1798156800.25", Some(day)),
        ("0001-01-01T00:00:00Z", Some(-62_135_596_800)),
        ("2026-13-01", None),
        ("soon", None),
        ("", None),
        ("2026-12-25Té", None),
        ("2026", None),
    ] {
        assert_eq!(parse_time(text), wanted, "{text}");
    }
    for seconds in [0, day + 86399, -1, 951_782_400, 4_102_444_799] {
        assert_eq!(parse_time(&iso(seconds)), Some(seconds));
    }
}

#[test]
fn requests_go_to_the_right_place() {
    assert_eq!(
        arr(AppType::Radarr).queue(&Paging::first(5)).raw.path,
        "api/v3/queue"
    );
    assert_eq!(
        arr(AppType::Lidarr).status().raw.path,
        "api/v1/system/status"
    );
    assert_eq!(bazarr::badges(&arr(AppType::Bazarr)).raw.path, "api/badges");
    let exclusions = |app| arr(app).list::<ImportListExclusion>().raw.path;
    assert_eq!(exclusions(AppType::Radarr), "api/v3/exclusions");
    assert_eq!(exclusions(AppType::Sonarr), "api/v3/importlistexclusion");
    let file = arr(AppType::Sonarr).log_file("a b/é%.txt").raw;
    assert_eq!(file.path, "api/v3/log/file/a%20b%2F%C3%A9%25.txt");
    assert!(file.text);
}

#[test]
fn writes_say_what_they_change() {
    let mut indexer = Indexer {
        name: "NZB".into(),
        ..Default::default()
    };
    indexer.id = 3;
    let save = arr(AppType::Sonarr).save(&indexer, true).raw;
    assert_eq!(
        (save.method, save.path.as_str()),
        (Method::Put, "api/v3/indexer/3")
    );
    assert_eq!(save.description, "Save indexer NZB");
    assert_eq!(save.query, [("forceSave".to_owned(), "true".to_owned())]);
    assert_eq!(save.invalidates[0], "api/v3/indexer");
    assert!(save.queueable);
    assert_eq!(save.body.as_deref(), Some(r#"{"id":3,"name":"NZB"}"#));
    assert!(!arr(AppType::Sonarr).test(&indexer, false).raw.queueable);

    let search = sonarr::search_episodes(&arr(AppType::Sonarr), &[4]).raw;
    let body: Value = from_str(search.body.as_deref().expect("body")).expect("json");
    assert_eq!(body, json!({"name": "EpisodeSearch", "episodeIds": [4]}));

    let profile = bazarr::set_series_profile(&arr(AppType::Bazarr), &[1, 2], None).raw;
    assert_eq!(profile.query.len(), 4);
}

#[test]
fn a_bulk_edit_sends_only_what_is_set() {
    let edit = BulkEdit {
        ids: vec![1],
        enable_rss: Some(false),
        ..Default::default()
    };
    let sent = arr(AppType::Radarr).edit_all::<Indexer>(&edit).raw;
    assert_eq!(
        sent.body.as_deref(),
        Some(r#"{"ids":[1],"enableRss":false}"#)
    );
}

#[test]
fn debug_output_hides_fields_without_a_name() {
    let movie: Movie = from_str(r#"{"brandNewToken":"hunter2"}"#).expect("decodes");
    assert!(!format!("{movie:?}").contains("hunter2"));
}

#[test]
fn a_library_decodes_quickly() {
    let one = r#"{"id":1,"title":"A","images":[{"coverType":"poster","url":"/x"}],"alternateTitles":[{"title":"B"}],"unknown":[1,2]}"#;
    let text = format!("[{}]", vec![one; 5000].join(","));
    let movies: List<Movie> = from_str(&text).expect("library");
    assert_eq!(movies.len(), 5000);
}
