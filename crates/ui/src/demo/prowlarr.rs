//! What the demo's Prowlarr answers.

use model::RawGet;
use serde_json::{Value, json};

const NAMES: [&str; 8] = [
    "1337x",
    "NZBgeek",
    "Nyaa",
    "The Pirate Bay",
    "DrunkenSlug",
    "TorrentLeech",
    "EZTV",
    "LimeTorrents",
];

fn usenet(index: usize) -> bool {
    matches!(index % 8, 1 | 4)
}

fn indexer(index: usize) -> Value {
    json!({
        "id": index + 1, "name": NAMES[index % 8], "enable": index != 6, "priority": 25 - index % 3,
        "protocol": if usenet(index) { "usenet" } else { "torrent" },
        "privacy": if usenet(index) || index == 5 { "private" } else { "public" },
        "supportsRss": true, "supportsSearch": true, "supportsRedirect": index.is_multiple_of(2),
        "supportsPagination": false, "appProfileId": 1, "tags": [], "fields": fields(),
        "capabilities": { "categories": [{ "id": if index == 2 { 5000 } else { 2000 } }] },
        "description": format!("{} is an index of releases.", NAMES[index % 8]),
        "indexerUrls": ["https://example.com/"], "implementation": "Cardigann",
        "implementationName": "Cardigann", "definitionName": NAMES[index % 8],
    })
}

fn fields() -> Value {
    json!([
        { "order": 0, "name": "definitionFile", "label": "Definition file", "type": "textbox", "hidden": "hidden" },
        { "order": 1, "name": "baseUrl", "label": "Base URL", "type": "select", "selectOptionsProviderAction": "getUrls",
          "value": "https://example.com/", "helpText": "The address of the indexer" },
        { "order": 2, "name": "baseSettings.queryLimit", "label": "Query limit", "type": "number", "advanced": true },
        { "order": 3, "name": "apikey", "label": "API key", "type": "textbox", "privacy": "apiKey", "value": "" },
        { "order": 4, "name": "info_key", "label": "How to get the key", "type": "info",
          "value": "<ol><li>Sign in on the site</li><li>Open <b>My settings</b></li><li>Copy the key</li></ol>" },
        { "order": 5, "name": "freeleech", "label": "Search freeleech only", "type": "checkbox", "value": false },
        { "order": 6, "name": "cardigannCaptcha", "label": "CAPTCHA", "type": "cardigannCaptcha" }
    ])
}

fn definition(index: usize) -> Value {
    let mut definition = indexer(index);
    definition["id"] = 0.into();
    definition["appProfileId"] = 0.into();
    definition
}

fn release(index: usize) -> Value {
    json!({
        "guid": format!("release-{index}"), "indexerId": index % 8 + 1, "indexer": NAMES[index % 8],
        "title": format!("The.Expanse.S0{}E{:02}.1080p.WEB.H264-GROUP", index % 6 + 1, index % 10 + 1),
        "size": 1_400_000_000_i64 + index as i64 * 73_000_000, "age": index, "ageMinutes": index as f64 * 1500. + 30.,
        "protocol": if usenet(index) { "usenet" } else { "torrent" },
        "seeders": if usenet(index) { Value::Null } else { json!((300 / (index + 1)).saturating_sub(5)) },
        "leechers": index % 5, "infoUrl": "https://example.com/1", "magnetUrl": "magnet:?xt=urn:btih:0",
    })
}

fn event(index: usize) -> Value {
    let (kind, data) = match index % 5 {
        0 => (
            "releaseGrabbed",
            json!({"grabTitle": "Andor.S02E01.1080p.WEB", "source": "Sonarr"}),
        ),
        3 => (
            "indexerRss",
            json!({"elapsedTime": "412", "queryResults": "100", "source": "Radarr"}),
        ),
        _ => (
            "indexerQuery",
            json!({"query": "the expanse", "queryType": "tvsearch", "elapsedTime": format!("{}", 200 + index * 13),
                "queryResults": format!("{}", index * 3), "source": "Prowlarr"}),
        ),
    };
    json!({"id": index + 1, "indexerId": index % 8 + 1, "date": "2026-12-01T10:00:00Z",
        "eventType": kind, "successful": index % 7 != 6, "data": data})
}

fn stat(index: usize) -> Value {
    let queries = 900 / (index + 1);
    json!({"indexerId": index + 1, "indexerName": NAMES[index % 8], "averageResponseTime": 240 + index * 830,
        "numberOfQueries": queries, "numberOfGrabs": queries / 9, "numberOfRssQueries": queries / 4,
        "numberOfAuthQueries": 0, "numberOfFailedQueries": if index == 2 { 14 } else { 0 }})
}

fn list(count: usize, make: impl Fn(usize) -> Value) -> Value {
    Value::Array((0..count).map(make).collect())
}

pub(super) fn answer(get: &RawGet, items: usize) -> Option<Value> {
    let some = items.min(8);
    let number = |name: &str| {
        let (_, value) = get.query.iter().find(|(key, _)| key == name)?;
        value.parse::<usize>().ok()
    };
    Some(match get.path.strip_prefix("api/v1/")? {
        "indexer" => list(some, indexer),
        "indexer/schema" => list(8, definition),
        path if path.starts_with("indexer/") && path[8..].parse::<usize>().is_ok() => {
            indexer(path[8..].parse::<usize>().unwrap_or(1).saturating_sub(1))
        }
        "indexerstatus" => match some {
            0 => json!([]),
            _ => {
                json!([{"id": 1, "indexerId": 3, "disabledTill": "2036-12-20T10:00:00Z", "mostRecentFailure": "2026-12-01T09:00:00Z"}])
            }
        },
        "indexer/categories" => json!([
            {"id": 2000, "name": "Movies", "subCategories": [{"id": 2040, "name": "Movies/HD"}, {"id": 2045, "name": "Movies/UHD"}]},
            {"id": 5000, "name": "TV", "subCategories": [{"id": 5040, "name": "TV/HD"}, {"id": 5070, "name": "TV/Anime"}]},
            {"id": 3000, "name": "Audio", "subCategories": [{"id": 3010, "name": "Audio/MP3"}]},
        ]),
        "appprofile" => json!([
            {"id": 1, "name": "Standard", "enableRss": true, "enableAutomaticSearch": true, "enableInteractiveSearch": true, "minimumSeeders": 1},
            {"id": 2, "name": "By hand", "enableRss": false, "enableAutomaticSearch": false, "enableInteractiveSearch": true, "minimumSeeders": 5},
        ]),
        "tag" => json!([{"id": 1, "label": "anime"}, {"id": 2, "label": "flaresolverr"}]),
        "search" => list(items, release),
        "history" => {
            let total = items * 3;
            let (page, size) = (
                number("page").unwrap_or(1).max(1),
                number("pageSize").unwrap_or(50),
            );
            let start = (page - 1) * size;
            let records: Vec<Value> = (start..total.min(start + size)).map(event).collect();
            json!({"page": page, "pageSize": size, "totalRecords": total, "records": records})
        }
        "indexerstats" => json!({
            "indexers": list(some, stat),
            "userAgents": [{"userAgent": "Sonarr/4.0", "numberOfQueries": 700, "numberOfGrabs": 60}, {"userAgent": "Radarr/6.1", "numberOfQueries": 400, "numberOfGrabs": 31}],
            "hosts": [{"host": "192.168.1.10", "numberOfQueries": 1100, "numberOfGrabs": 91}],
        }),
        _ => return None,
    })
}
