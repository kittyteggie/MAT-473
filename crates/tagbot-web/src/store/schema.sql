
CREATE TABLE IF NOT EXISTS web_logins (
    token_hash TEXT PRIMARY KEY,
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    expires TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS web_sessions (
    token_hash TEXT PRIMARY KEY,
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    created TEXT NOT NULL,
    expires TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS web_sessions_user ON web_sessions(guild_id, user_id);
CREATE TABLE IF NOT EXISTS web_comments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    tag_id TEXT NOT NULL,
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    content TEXT NOT NULL,
    created TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS web_comments_tag ON web_comments(tag_id, id);
CREATE INDEX IF NOT EXISTS web_comments_guild ON web_comments(guild_id, created);
DROP TABLE IF EXISTS web_broken;
CREATE TABLE IF NOT EXISTS web_index (
    tag_id TEXT PRIMARY KEY,
    stamp TEXT NOT NULL,              -- COALESCE(edited, created) del tag al comprobarlo
    status TEXT NOT NULL,             -- ok | dead | error | empty | discord
    kind TEXT NOT NULL DEFAULT '',    -- image, video, audio, youtube, file, link, embed, text
    thumb TEXT NOT NULL DEFAULT '',   -- URL original de la que sale la miniatura
    count INTEGER NOT NULL DEFAULT 0, -- nº de archivos que enseña
    reason TEXT NOT NULL DEFAULT '',
    verified INTEGER NOT NULL DEFAULT 0, -- 1 si ya se comprobó contra internet
    fails INTEGER NOT NULL DEFAULT 0,
    checked TEXT NOT NULL,
    next TEXT NOT NULL                -- cuándo toca volver a comprobarlo
);
CREATE INDEX IF NOT EXISTS web_index_next ON web_index(next);
-- Un reemplazo desde JSON puede cambiar el texto sin cambiar las fechas originales.
CREATE TRIGGER IF NOT EXISTS web_index_invalidate AFTER UPDATE OF content ON tags
WHEN OLD.content <> NEW.content
BEGIN
    DELETE FROM web_index WHERE tag_id=NEW.id;
END;
CREATE TABLE IF NOT EXISTS web_unfurl (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    expires REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS web_follows (
    guild_id TEXT NOT NULL,
    follower_id TEXT NOT NULL,
    followed_id TEXT NOT NULL,
    created TEXT NOT NULL,
    PRIMARY KEY (guild_id, follower_id, followed_id)
);
CREATE INDEX IF NOT EXISTS web_follows_followed ON web_follows(guild_id, followed_id);
CREATE TABLE IF NOT EXISTS web_reactions (
    tag_id TEXT NOT NULL,
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    emoji TEXT NOT NULL,
    created TEXT NOT NULL,
    PRIMARY KEY (tag_id, user_id, emoji)
);
CREATE TABLE IF NOT EXISTS web_collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    name TEXT NOT NULL,
    created TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS web_collection_items (
    collection_id INTEGER NOT NULL REFERENCES web_collections(id) ON DELETE CASCADE,
    tag_id TEXT NOT NULL,
    added TEXT NOT NULL,
    PRIMARY KEY (collection_id, tag_id)
);
CREATE TABLE IF NOT EXISTS web_views (
    tag_id TEXT NOT NULL,
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    day TEXT NOT NULL,
    PRIMARY KEY (tag_id, user_id, day)
);
CREATE INDEX IF NOT EXISTS web_views_day ON web_views(guild_id, day);
CREATE INDEX IF NOT EXISTS web_views_user ON web_views(guild_id, user_id);
CREATE TABLE IF NOT EXISTS web_prefs (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (guild_id, user_id, key)
);
CREATE TABLE IF NOT EXISTS web_guess (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    correct INTEGER NOT NULL DEFAULT 0,
    total INTEGER NOT NULL DEFAULT 0,
    streak INTEGER NOT NULL DEFAULT 0,
    best INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS web_milestones (
    tag_id TEXT NOT NULL,
    milestone INTEGER NOT NULL,
    PRIMARY KEY (tag_id, milestone)
);
CREATE TABLE IF NOT EXISTS web_awards (
    guild_id TEXT NOT NULL,
    week TEXT NOT NULL,
    user_id TEXT NOT NULL,
    tag_id TEXT NOT NULL,
    PRIMARY KEY (guild_id, week)
);
CREATE TABLE IF NOT EXISTS web_uploads (
    file TEXT PRIMARY KEY,
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    size INTEGER NOT NULL,
    created TEXT NOT NULL
);
