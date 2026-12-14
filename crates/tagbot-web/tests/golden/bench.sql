-- Los mismos 2000 tags, votos, reacciones y guardados en ambos lenguajes.
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<2000)
INSERT INTO tags(id,guild_id,name,name_key,content,owner_id,created,uses)
SELECT printf('%032x',i),'1','Piñata '||i,'piñata '||i,'Hola 🐱 '||i,i%30,
       datetime('2026-01-01','+'||i||' seconds'),i%197 FROM n;
INSERT INTO tag_votes SELECT id,'1','7',1,created FROM tags;
INSERT INTO web_reactions SELECT id,'1','7','🔥',created FROM tags WHERE uses%2=0;
INSERT INTO web_collections VALUES(1,'1','7','Favoritos','2026-01-01');
INSERT INTO web_collection_items SELECT 1,id,created FROM tags WHERE uses%5=0;
