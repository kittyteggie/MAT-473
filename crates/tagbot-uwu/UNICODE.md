# Unicode en uwu.py

La referencia usa CPython 3.13.5 y Unicode 15.1. Las tablas generadas con
`tools/golden/uwu_tables.py` fijan las propiedades, los cambios de caja, las clases de
`re` y las sustituciones de glifos de esa versión. La tabla de glifos incluye el resultado
de consultar nombres y categorías, aplicar NFKD y recorrer las tablas de uwuglyphs.py.
El módulo original no usa casefold.

Rust 1.100.1 y unicode-normalization 0.1.26 usan Unicode 18.0. Los caracteres no
asignados en 15.1 interrumpen la composición NFC. La prueba unicode_15_1 compara
bloques de 512 caracteres con Python e incluye secuencias con una marca combinante.
La versión de regex-syntax 0.8.12 usa Unicode 16.0. Los límites se comprueban con
las clases de Python y las expresiones insensibles a mayúsculas incluyen İ, ı, ſ y K.

## Asignaciones nuevas en 16.0 (5185)

Rangos de V16_0 en la tabla de edad de regex-syntax.

U+0897, U+1B4E–U+1B4F, U+1B7F, U+1C89–U+1C8A, U+2427–U+2429, U+31E4–U+31E5, U+A7CB–U+A7CD,
U+A7DA–U+A7DC, U+105C0–U+105F3, U+10D40–U+10D65, U+10D69–U+10D85, U+10D8E–U+10D8F,
U+10EC2–U+10EC4, U+10EFC, U+11380–U+11389, U+1138B, U+1138E, U+11390–U+113B5,
U+113B7–U+113C0, U+113C2, U+113C5, U+113C7–U+113CA, U+113CC–U+113D5, U+113D7–U+113D8,
U+113E1–U+113E2, U+116D0–U+116E3, U+11BC0–U+11BE1, U+11BF0–U+11BF9, U+11F5A,
U+13460–U+143FA, U+16100–U+16139, U+16D40–U+16D79, U+18CFF, U+1CC00–U+1CCF9,
U+1CD00–U+1CEB3, U+1E5D0–U+1E5FA, U+1E5FF, U+1F8B2–U+1F8BB, U+1F8C0–U+1F8C1, U+1FA89,
U+1FA8F, U+1FABE, U+1FAC6, U+1FADC, U+1FADF, U+1FAE9, U+1FBCB–U+1FBEF

## Otras asignaciones hasta 18.0 (17810)

Caracteres públicos de is_public_assigned en unicode-normalization que en la
referencia tienen categoría Cn, excluidos los del apartado anterior.

U+0558, U+058B–U+058C, U+05C8–U+05C9, U+088F, U+0B53–U+0B54, U+0C5C, U+0CDC, U+1ACF–U+1AF0,
U+208F, U+209D–U+209F, U+20C1–U+20C4, U+2B96, U+2E60–U+2E63, U+A7CE–U+A7CF, U+A7D2, U+A7D4,
U+A7DD, U+A7E2, U+A7F1, U+AB6C–U+AB6D, U+FBC3–U+FBD2, U+FD90–U+FD91, U+FDC8–U+FDCE,
U+107BB–U+107BF, U+10940–U+10959, U+10EC5–U+10EC7, U+10EC9–U+10EEE, U+10EF0–U+10EFB,
U+11B0A, U+11B60–U+11B67, U+11DB0–U+11DDB, U+11DE0–U+11DE9, U+11DF0–U+11DF1, U+1246F,
U+12475–U+1247F, U+12550–U+12686, U+16EA0–U+16EB8, U+16EBB–U+16ED3, U+16FF2–U+16FF6,
U+187F8–U+187FF, U+18CD6–U+18CDA, U+18D09–U+18D20, U+18D80–U+18DF2, U+18E00–U+19191,
U+191A0–U+191D2, U+1B123–U+1B128, U+1B168, U+1CCFA–U+1CCFC, U+1CEBA–U+1CED0,
U+1CED2–U+1CED4, U+1CEDD–U+1CEFD, U+1D127–U+1D128, U+1D1EB–U+1D1FF, U+1D250–U+1D281,
U+1D6A6, U+1DB00–U+1DB1C, U+1DF1F–U+1DF24, U+1DF2B–U+1DF81, U+1DF90–U+1DF96,
U+1DFCD–U+1DFFF, U+1E6C0–U+1E6DE, U+1E6E0–U+1E6F5, U+1E6FE–U+1E6FF, U+1F1AE,
U+1F6D8–U+1F6D9, U+1F777–U+1F77A, U+1F7DA–U+1F7DB, U+1F7F1–U+1F7FF, U+1F8D0–U+1F8D8,
U+1FA54–U+1FA57, U+1FA8A–U+1FA8E, U+1FAC8, U+1FACC–U+1FACD, U+1FADD, U+1FAEA–U+1FAEB,
U+1FAEF, U+1FAF9–U+1FAFA, U+1FBFA, U+2B73A–U+2B73F, U+2B81E, U+2CEA2–U+2CEAD,
U+323B0–U+33479, U+3D000–U+3FC3F
