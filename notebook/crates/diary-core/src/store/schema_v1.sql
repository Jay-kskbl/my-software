-- My Diary 数据库 v1（plan-v1.3 §4.3）
-- PRAGMA journal_mode / synchronous / foreign_keys 由 Store::open 在迁移之外设置（不能放进事务）。
-- 与计划的差异（均为补充，不改变语义）：
--   1. reminder_log.outcome 增加 'missed'：「只取最近一个已到点的时段」时，把更早未触发的时段记为错过（§3.4.1 第 4 条）；
--   2. 为 todos 增加按 series_id 的索引：取消勾选时查找「由它生成的下一条」（§3.10.5）。

CREATE TABLE entries (
    id          TEXT PRIMARY KEY,
    entry_date  TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    source      TEXT NOT NULL CHECK (source IN ('quick','main','makeup','import')),
    char_count  INTEGER NOT NULL,
    enc_ver     INTEGER NOT NULL DEFAULT 1,
    nonce       BLOB NOT NULL,
    ciphertext  BLOB NOT NULL,
    deleted_at  INTEGER
);
CREATE INDEX idx_entries_date  ON entries(entry_date) WHERE deleted_at IS NULL;
CREATE INDEX idx_entries_trash ON entries(deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE app_state (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE day_marks (
    entry_date TEXT PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind IN ('rest')),
    created_at INTEGER NOT NULL
);

CREATE TABLE reminder_log (
    day      TEXT NOT NULL,
    slot     TEXT NOT NULL CHECK (slot IN ('noon','evening')),
    fired_at INTEGER NOT NULL,
    outcome  TEXT NOT NULL CHECK (outcome IN ('shown','missed','made_up','dismissed','rest','muted')),
    PRIMARY KEY (day, slot)
);

CREATE TABLE year_archives (
    year        INTEGER PRIMARY KEY,
    archived_at INTEGER NOT NULL,
    entry_count INTEGER NOT NULL,
    readonly    INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE drafts (
    slot       TEXT PRIMARY KEY CHECK (slot IN ('quick','main','makeup')),
    started_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    nonce      BLOB NOT NULL,
    ciphertext BLOB NOT NULL
);

CREATE TABLE todos (
    id            TEXT PRIMARY KEY,
    parent_id     TEXT REFERENCES todos(id),
    series_id     TEXT,
    start_date    TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    done_at       INTEGER,
    due_date      TEXT,
    due_at        INTEGER,
    remind_offset INTEGER,
    remind_at     INTEGER,
    reminded_at   INTEGER,
    snooze_count  INTEGER NOT NULL DEFAULT 0,
    repeat_rule   TEXT,
    priority      INTEGER NOT NULL DEFAULT 1 CHECK (priority IN (0,1,2)),
    is_private    INTEGER NOT NULL DEFAULT 0,
    position      INTEGER NOT NULL,
    enc_ver       INTEGER NOT NULL DEFAULT 1,
    nonce         BLOB NOT NULL,
    ciphertext    BLOB NOT NULL,
    deleted_at    INTEGER,
    CHECK (due_date IS NULL OR due_at IS NULL),
    CHECK (parent_id IS NULL OR (series_id IS NULL AND repeat_rule IS NULL AND due_date IS NULL
                                 AND due_at IS NULL AND remind_offset IS NULL))
);
CREATE INDEX idx_todos_open   ON todos(position)   WHERE deleted_at IS NULL AND done_at IS NULL AND parent_id IS NULL;
CREATE INDEX idx_todos_done   ON todos(done_at)    WHERE deleted_at IS NULL AND done_at IS NOT NULL;
CREATE INDEX idx_todos_remind ON todos(remind_at)  WHERE remind_at IS NOT NULL AND done_at IS NULL AND deleted_at IS NULL;
CREATE INDEX idx_todos_parent ON todos(parent_id)  WHERE parent_id IS NOT NULL;
CREATE INDEX idx_todos_trash  ON todos(deleted_at) WHERE deleted_at IS NOT NULL;
CREATE INDEX idx_todos_series ON todos(series_id)  WHERE series_id IS NOT NULL;

CREATE TABLE key_store (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    kdf_salt            BLOB NOT NULL,
    kdf_params          TEXT NOT NULL,
    wrapped_by_password BLOB NOT NULL,
    wrapped_by_dpapi    BLOB,
    wrapped_by_recovery BLOB,
    recovery_salt       BLOB,
    pin_blob            BLOB,
    password_hint       TEXT,
    key_version         INTEGER NOT NULL
);

CREATE TABLE unlock_log (ts INTEGER NOT NULL, ok INTEGER NOT NULL);
