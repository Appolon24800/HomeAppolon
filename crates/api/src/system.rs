//! What the four Servarr applications share about themselves: status, health, tasks, files.

use crate::prelude::*;

names! {
    HealthLevel {
        Ok = "ok",
        Notice = "notice",
        Warning = "warning",
        Error = "error",
    }
    BackupKind {
        Scheduled = "scheduled",
        Manual = "manual",
        Update = "update",
    }
    CommandPriority {
        Normal = "normal",
        High = "high",
        Low = "low",
    }
    CommandStatus {
        Queued = "queued",
        Started = "started",
        Completed = "completed",
        Failed = "failed",
        Aborted = "aborted",
        Cancelled = "cancelled",
        Orphaned = "orphaned",
    }
    CommandResult {
        Unknown = "unknown",
        Successful = "successful",
        Unsuccessful = "unsuccessful",
        Indeterminate = "indeterminate",
    }
    CommandTrigger {
        Unspecified = "unspecified",
        Manual = "manual",
        Scheduled = "scheduled",
    }
    RuntimeMode {
        Console = "console",
        Service = "service",
        Tray = "tray",
    }
    DatabaseType {
        SqLite = "sqLite",
        PostgreSQL = "postgreSQL",
    }
    UpdateMechanism {
        BuiltIn = "builtIn",
        Script = "script",
        External = "external",
        Apt = "apt",
        Docker = "docker",
    }
    FileKind {
        Parent = "parent",
        Drive = "drive",
        Folder = "folder",
        File = "file",
    }
}

record! {
    SystemStatus {
        app_name: String,
        instance_name: String,
        version: String,
        build_time: When,
        is_debug: bool,
        is_production: bool,
        is_admin: bool,
        is_user_interactive: bool,
        startup_path: String,
        app_data: String,
        os_name: String,
        os_version: String,
        is_net_core: bool,
        is_linux: bool,
        is_osx: bool,
        is_windows: bool,
        is_docker: bool,
        is_containerized: bool,
        mode: RuntimeMode,
        branch: String,
        database_type: DatabaseType,
        database_version: String,
        authentication: Authentication,
        migration_version: i64,
        url_base: String,
        runtime_version: String,
        runtime_name: String,
        start_time: When,
        package_version: String,
        package_author: String,
        package_update_mechanism: UpdateMechanism,
        package_update_mechanism_message: String,
        sqlite_version: String,
    }
    HealthIssue {
        id: i64,
        source: String,
        kind("type"): HealthLevel,
        message: String,
        wiki_url: String,
    }
    DiskSpace {
        id: i64,
        path: String,
        label: String,
        free_space: i64,
        total_space: i64,
    }
    ScheduledTask {
        id: i64,
        name: String,
        task_name: String,
        interval: i64,
        last_execution: When,
        last_start_time: When,
        next_execution: When,
        last_duration: String,
    }
    Command {
        id: i64,
        name: String,
        command_name: String,
        message: String,
        /// What the command was started with.
        body: BTreeMap<String, Value>,
        priority: CommandPriority,
        status: CommandStatus,
        result: CommandResult,
        queued: When,
        started: When,
        ended: When,
        duration: String,
        exception: String,
        trigger: CommandTrigger,
    }
    Backup {
        id: i64,
        name: String,
        path: String,
        kind("type"): BackupKind,
        size: i64,
        time: When,
    }
    AppUpdate {
        id: i64,
        version: String,
        branch: String,
        release_date: When,
        file_name: String,
        url: String,
        installed: bool,
        installed_on: When,
        installable: bool,
        latest: bool,
        changes: Option<UpdateChanges>,
        hash: String,
    }
    UpdateChanges {
        new: Vec<String>,
        fixed: Vec<String>,
    }
    LogEntry {
        id: i64,
        time: When,
        exception: String,
        exception_type: String,
        level: String,
        logger: String,
        message: String,
        method: String,
    }
    LogFile {
        id: i64,
        filename: String,
        last_write_time: When,
        contents_url: String,
        download_url: String,
    }
    FileListing {
        parent: String,
        directories: Vec<FileEntry>,
        files: Vec<FileEntry>,
    }
    FileEntry {
        kind("type"): FileKind,
        name: String,
        path: String,
        extension: String,
        size: i64,
        last_modified: When,
    }
    FileSystemMediaFile {
        path: String,
        relative_path: String,
        name: String,
    }
    CustomFilter {
        id: i64,
        kind("type"): String,
        label: String,
        filters: Vec<BTreeMap<String, Value>>,
    }
}

impl Arr {
    pub fn status(&self) -> Get<SystemStatus> {
        self.get("system/status", ttl::LIBRARY)
    }

    pub fn health(&self) -> Get<List<HealthIssue>> {
        self.get("health", ttl::SETTINGS)
    }

    /// Prowlarr has none.
    pub fn disk_space(&self) -> Get<List<DiskSpace>> {
        self.get("diskspace", ttl::LIBRARY)
    }

    pub fn tasks(&self) -> Get<List<ScheduledTask>> {
        self.get("system/task", ttl::SETTINGS)
    }

    /// Running and recent commands.
    pub fn commands(&self) -> Get<List<Command>> {
        self.get("command", std::time::Duration::from_secs(5))
    }

    pub fn command_status(&self, id: i64) -> Get<Command> {
        self.get(&format!("command/{id}"), std::time::Duration::ZERO)
    }

    pub fn cancel_command(&self, id: i64) -> Write {
        self.write(
            model::Method::Delete,
            &format!("command/{id}"),
            "Cancel command",
            &["command"],
        )
        .now_only()
    }

    /// Starts `name`. `body` is an object with what the command needs, or null.
    pub fn command(&self, name: &str, body: Value, description: &str) -> Write<Command> {
        let mut fields = match body {
            Value::Object(fields) => fields,
            _ => serde_json::Map::new(),
        };
        fields.insert("name".to_owned(), name.into());
        let write = self.write(
            model::Method::Post,
            "command",
            description,
            &["command", "system/task"],
        );
        with_body(write, &fields)
    }

    /// Runs a scheduled task now.
    pub fn run_task(&self, task: &ScheduledTask) -> Write<Command> {
        self.command(&task.task_name, Value::Null, &format!("Run {}", task.name))
    }

    pub fn install_update(&self) -> Write<Command> {
        self.command("ApplicationUpdate", Value::Null, "Install update")
            .now_only()
    }

    pub fn create_backup(&self) -> Write<Command> {
        self.command("Backup", Value::Null, "Create backup")
            .now_only()
            .invalidates(self.path("system/backup"))
    }

    pub fn sync_import_lists(&self) -> Write<Command> {
        self.command("ImportListSync", Value::Null, "Sync import lists")
    }

    pub fn backups(&self) -> Get<List<Backup>> {
        self.get("system/backup", ttl::SETTINGS)
    }

    pub fn delete_backup(&self, backup: &Backup) -> Write {
        self.write(
            model::Method::Delete,
            &format!("system/backup/{}", backup.id),
            format!("Delete backup {}", backup.name),
            &["system/backup"],
        )
    }

    /// Replaces the server's data. The server needs a restart afterwards.
    pub fn restore_backup(&self, backup: &Backup) -> Write {
        self.write(
            model::Method::Post,
            &format!("system/backup/restore/{}", backup.id),
            format!("Restore backup {}", backup.name),
            &[""],
        )
        .now_only()
    }

    /// Restores a backup file from the phone.
    pub fn restore_backup_file(&self, path: std::path::PathBuf, name: &str) -> Write {
        self.write(
            model::Method::Post,
            "system/backup/restore/upload",
            format!("Restore backup {name}"),
            &[""],
        )
        .upload(model::Upload {
            field: "restore".to_owned(),
            path,
            file_name: name.to_owned(),
        })
    }

    pub fn restart(&self) -> Write {
        self.write(model::Method::Post, "system/restart", "Restart server", &[])
            .now_only()
    }

    pub fn shut_down(&self) -> Write {
        let path = "system/shutdown";
        self.write(model::Method::Post, path, "Shut down server", &[])
            .now_only()
    }

    pub fn updates(&self) -> Get<List<AppUpdate>> {
        self.get("update", ttl::LIBRARY)
    }

    /// `level` is `info`, `warn` or `error`, and the lower ones hold the higher ones too.
    pub fn log(&self, paging: &Paging, level: Option<&str>) -> Get<Page<LogEntry>> {
        let get = paging.apply(self.get("log", ttl::QUEUE));
        match level {
            Some(level) => get.query("level", level),
            None => get,
        }
    }

    pub fn log_files(&self) -> Get<List<LogFile>> {
        self.get("log/file", ttl::SETTINGS)
    }

    pub fn update_log_files(&self) -> Get<List<LogFile>> {
        self.get("log/file/update", ttl::SETTINGS)
    }

    pub fn log_file(&self, name: &str) -> Get<String> {
        self.get(&format!("log/file/{}", segment(name)), ttl::QUEUE)
            .text()
    }

    pub fn update_log_file(&self, name: &str) -> Get<String> {
        self.get(&format!("log/file/update/{}", segment(name)), ttl::QUEUE)
            .text()
    }

    /// The folders and files below `path` on the server. An empty path lists the drives.
    pub fn browse(&self, path: &str, files: bool) -> Get<FileListing> {
        self.get("filesystem", ttl::QUEUE)
            .query("path", path)
            .query("includeFiles", files)
            .query("allowFoldersWithoutTrailingSlashes", true)
    }

    pub fn media_files(&self, path: &str) -> Get<List<FileSystemMediaFile>> {
        self.get("filesystem/mediafiles", ttl::QUEUE)
            .query("path", path)
    }
}
