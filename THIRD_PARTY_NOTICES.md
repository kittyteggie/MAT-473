# Avisos de terceros

## NotSoBot

Se consultó y adaptó el subsistema público de tags de **NotSoBot/notsobot.ts**, autor declarado
`cakedan`, con licencia `MIT` declarada en su `package.json`.

- Repositorio: <https://github.com/NotSoBot/notsobot.ts>
- Revisión: `55a92b634771b65bfd41af1d941859440f819410`
- Contrato de exportación: `src/utils/formatter/commands/tag.export.ts`, función `exportTags`.
- Sintaxis, división de argumentos, evaluación diferida y funciones: `src/utils/tags/index.ts`.
- El catálogo `crates/tagbot-engine/upstream_functions.json` procede de `TagFunctionsToString`
  en esa revisión.

`crates/tagbot-engine` es una adaptación acotada de la sintaxis y del comportamiento de las
funciones locales; el importador y la exportación de `crates/tagbot-core` adaptan el contrato
JSON. El cliente de Discord y el almacenamiento son una implementación independiente. No se
incluyen los servicios privados ni las credenciales de NotSoBot. Este proyecto no está afiliado
a NotSoBot.

## MIT License — NotSoBot/notsobot.ts

Copyright (c) cakedan and NotSoBot contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Fuentes de la web

La web usa dos tipografías bajo la SIL Open Font License 1.1, en `crates/tagbot-site/static/`
(`bricolage-1.woff2` y `geist-1.woff2`, subconjunto latino):

- **Bricolage Grotesque** — Copyright 2022 The Bricolage Grotesque Project Authors
  (https://github.com/ateliertriay/bricolage)
- **Geist** — Copyright 2024 The Geist Project Authors (https://github.com/vercel/geist-font)

El texto completo de la licencia está en `crates/tagbot-site/static/OFL.txt`.

## Datos de Unicode

Las tablas de letras parecidas de `crates/tagbot-uwu` salen de `confusables.txt` (Unicode Security
Mechanisms, https://www.unicode.org/Public/security/latest/confusables.txt), y las tablas de
propiedades y de plegado de mayúsculas de varios crates se generaron con los datos de Unicode 15.1
que trae CPython 3.13 — Copyright © Unicode, Inc. Se distribuyen bajo la Unicode License v3
(https://www.unicode.org/license.txt).

## Dependencias de Rust

El binario enlaza los crates de `Cargo.lock`, todos con licencias permisivas (MIT, Apache-2.0,
BSD, ISC, Zlib, Unicode-3.0 y similares). La lista completa, con la licencia que declara cada uno,
está en [docs/DEPENDENCIAS.md](docs/DEPENDENCIAS.md).

## Programas externos

`ffmpeg`, ImageMagick y `yt-dlp` no se distribuyen con el proyecto: el bot los ejecuta si están
instalados, cada uno con su licencia.
