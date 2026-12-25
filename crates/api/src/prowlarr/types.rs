//! What this application calls its own.

use crate::prelude::*;

record! {
    IndexerStats {
        id: i64,
        indexers: Vec<IndexerStat>,
        user_agents: Vec<UserAgentStats>,
        hosts: Vec<HostStats>,
    }
    IndexerStat {
        indexer_id: i64,
        indexer_name: String,
        average_response_time: i64,
        average_grab_response_time: i64,
        number_of_queries: i64,
        number_of_grabs: i64,
        number_of_rss_queries: i64,
        number_of_auth_queries: i64,
        number_of_failed_queries: i64,
        number_of_failed_grabs: i64,
        number_of_failed_rss_queries: i64,
        number_of_failed_auth_queries: i64,
    }
    UserAgentStats {
        user_agent: String,
        number_of_queries: i64,
        number_of_grabs: i64,
    }
    HostStats {
        host: String,
        number_of_queries: i64,
        number_of_grabs: i64,
    }
    LocalizationOption {
        name: String,
        value: String,
    }
}
