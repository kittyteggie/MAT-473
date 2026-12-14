"""Contratos de tagbot/bot.py, messages.py y discord.ext.commands. Sin red ni datos reales."""
import asyncio
import inspect
import json
import sys
from pathlib import Path
from unittest.mock import AsyncMock, patch
from typing import get_args
from types import SimpleNamespace

import discord
from discord.ext.commands import Context, UserInputError
from discord.ext.commands.view import StringView, _quotes

sys.path.insert(0, str(Path.cwd()))
from tagbot.bot import Config, TagBot, Web
from tagbot.help import command_topic
from tagbot import messages

ROOT = Path(__file__).resolve().parents[2] / 'crates/tagbot-discord'


def save(path, data):
    (ROOT / path).write_text(json.dumps(data, ensure_ascii=False, indent=2) + '\n')


def param(p):
    union = get_args(p.converter)
    kind = {str: 'Text', bool: 'Bool', int: 'Int', discord.Attachment: 'Attachment',
            discord.Member: 'Member'}[union[0] if union else p.converter]
    result = dict(name=p.name, kind=kind)
    if not p.required:
        result.update(optional=True, default=p.default)
    if union:
        result.update(backtrack=True)
    if p.kind == inspect.Parameter.KEYWORD_ONLY:
        result.update(rest=True)
    return result


def command(c):
    checks = [f.__qualname__.split('.')[0] for f in c.checks]
    assert set(checks) <= {'guild_only', 'has_guild_permissions'}
    cd = c._buckets._cooldown
    return dict(name=c.qualified_name, aliases=c.aliases, cog=c.cog_name, topic=command_topic(c),
                hidden=c.hidden, signature=c.signature, description=c.description, help=c.help,
                guild_only='guild_only' in checks, manage_guild='has_guild_permissions' in checks,
                cooldown=[cd.rate, cd.per] if cd else None,
                dynamic=c._buckets.__class__.__name__ == 'DynamicCooldownMapping',
                params=[param(p) for p in c.clean_params.values()])


async def main():
    assert discord.__version__ == '2.7.1'
    config = Config(database_path=':memory:', backup_keep=0)
    # No arrancar el servidor web ni la sincronización.
    with patch.object(Web, 'cog_load', AsyncMock()), patch.object(Web, 'cog_unload', AsyncMock()):
        async with TagBot(config) as bot:
            bot.tree.sync = AsyncMock()
            await bot.setup_hook()
            await bot.add_cog(Web(bot))
            save('src/slash.json', [c.to_dict(bot.tree) for c in bot.tree.get_commands()])
            save('src/commands.json', [command(c) for c in sorted(bot.walk_commands(), key=lambda c:c.qualified_name)])
            # Ejecutar los convertidores reales. El miembro requiere un gateway y se prueba en Rust.
            args = []
            for c in sorted(bot.walk_commands(), key=lambda c: c.qualified_name):
                if c.qualified_name == 'tag list':
                    continue
                for text in ['', ' ', 'hola', 'hola  mundo ', '"mi tag"   "argumento"', '«tag» 新',
                             'e\u0301 💙', 'a\n b\t c', '"sin cierre', ' TRUE', 'off', 'سلام']:
                    msg = SimpleNamespace(attachments=[{'id': '1'}], _state=bot._connection)
                    ctx = Context(bot=bot, message=msg, command=c, view=StringView(text))
                    try:
                        await c._parse_arguments(ctx)
                        parsed = dict(zip(c.clean_params, ctx.args[2:]), **ctx.kwargs)
                    except UserInputError:
                        parsed = None
                    args.append([c.qualified_name, text, parsed])
            save('tests/golden/args.json', args)
    cases = []
    for quote, close in _quotes.items():
        for s in ['', 'a b', '💙', 'a\\'+close, '«hola»', 'no sé', 'e\u0301', 'שלום', '\\', 'x\n#', 'á\u001cñ']:
            for raw in [quote+s+close+'   resto', quote+s, 'a'+quote+s, quote+s+close+'x', s+'\\'+quote]:
                view = StringView(raw)
                view.skip_ws()
                try:
                    word = view.get_quoted_word()
                    cases.append([raw, word, view.read_rest().strip()])
                except UserInputError:
                    cases.append([raw, None, None])
    save('tests/golden/words.json', cases)
    texts = ['','`hola`','שלום','@everyone **texto**', '<@123456789012345678>', 'a\nb','😍'*100, 'a '*1000,
             'https://a.b/_a_b', '# hola','> hola','- uno','~~`\\','[a](b)','@here', 'e\u0301']
    save('tests/golden/messages.json', [[s,messages.code(s),messages.usage(',',s),messages.failure('mal',s).to_dict()] for s in texts])


asyncio.run(main())
