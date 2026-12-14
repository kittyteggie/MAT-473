PRAGMA foreign_keys=ON;
CREATE TABLE tags (
                id TEXT PRIMARY KEY,
                guild_id TEXT NOT NULL,
                name TEXT NOT NULL,
                name_key TEXT NOT NULL,
                content TEXT NOT NULL DEFAULT '',
                owner_id TEXT NOT NULL,
                alias_of TEXT REFERENCES tags(id) ON DELETE RESTRICT,
                created TEXT NOT NULL,
                edited TEXT,
                last_used TEXT,
                uses INTEGER NOT NULL DEFAULT 0,
                locked INTEGER NOT NULL DEFAULT 0,
                nsfw INTEGER NOT NULL DEFAULT 0,
                imported INTEGER NOT NULL DEFAULT 0,
                source_id TEXT,
                source_json TEXT NOT NULL DEFAULT '{}',
                UNIQUE(guild_id, name_key)
            );
CREATE INDEX tags_guild_source ON tags(guild_id, source_id);
CREATE INDEX tags_alias ON tags(alias_of);
CREATE TABLE tag_votes (
                tag_id TEXT NOT NULL,
                guild_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                value INTEGER NOT NULL CHECK (value IN (-1, 1)),
                created TEXT NOT NULL,
                PRIMARY KEY (tag_id, user_id)
            );
CREATE INDEX tag_votes_guild ON tag_votes(guild_id, tag_id);
