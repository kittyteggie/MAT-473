"""Oráculo de engine.py, functions.py y formatting.py. Desde python-ref con la venv de desarrollo."""
import ast
import dataclasses
from datetime import datetime, UTC
import json
from pathlib import Path
import random
import sys
import uuid
import warnings
from unittest.mock import patch

sys.path.insert(0, str(Path.cwd()))
from tagbot import engine as e, functions as f, formatting as fmt
from tagbot.errors import TagError
import engine_fuzz_boundaries as boundaries

DEST = Path("../crates/tagbot-engine/tests/golden")
NOW = 1700000000.125
SEED = 98765
ARGS = 'uno "dos palabras" tres "a|b"'
ANA = dict(id="42", name="Ana", nick="Anita", mention="<@42>", status="online",
           tag="ana#1234", discriminator="1234", avatar="https://example.org/ana.png")
CTX = dict(user=ANA, users={"42": ANA, "43": dict(id="43", name="Other", nick="Straße",
    tag="o#1", status="offline"), "44": dict(id="44", name="Óscar", nick="O", status="idle")},
    guild="Servidor", guild_id="200", member_count=123, channel="general", channel_id="321",
    channel_mention="<#321>", channels={"321": dict(id="321", name="general", mention="<#321>"),
    "12": dict(id="12", name="otro", mention="<#12>")}, prefix=",", tag_name="padre",
    tag_id="777", tag_owner_id="42", storage_tag_id="local", tag_content="{args}",
    message_content="👋 hola", isfromai=True, guild_json=dict(id="200", name="Perú"),
    channel_json=dict(id="321", name="general"), message_json=dict(id="99", text="a|b"),
    reply_json=dict(id="100", text="sí"), max_file_size=1024)
CHILD = "{tagname}/{tagid}/{tagownerid}/{args}/{ismaintag}/{getserver:x|nada}"
SPECIAL = ["", " ", "abc", "Árbol 🍰", "اَلْعَرَبِيَّةُ", "👩🏽‍💻", "e\u0301", "ß", "123",
           "0", "1", "2", "-1", "3.25", "x|y", "a\\|b", "\n", "a\nb", "a\\b", "<@!43>",
           "A_B-foo.txt", 'a"b', "a\t b", "true", "∞", "{user}", "{arg:3}"]

def write(name, data):
    (DEST/name).write_text(json.dumps(data, ensure_ascii=False, separators=(",", ":"))+"\n")

class Clock(datetime):
    @classmethod
    def now(cls, tz=None):
        return datetime.fromtimestamp(NOW,tz or UTC)

class Fake:
    def __init__(self):
        self.calls = []
        self.store = {}

    def lookup(self, key):
        self.calls.append(["tag",key])
        if key=="missing":
            raise TagError("No existe.")
        return dict(id="child",source_id=key,name="hijo",owner_id="43",
                    content="{tag:loop}" if key=="loop" else CHILD)

    def storage(self, tag, scope, ident, action, key, value):
        self.calls.append(["storage", tag, scope, ident, action, key, value])
        data=self.store.setdefault((tag,scope,ident),{})
        if action=="set":
            data[key]=value
        if action=="delete":
            data.pop(key,None)
        if action=="get":
            return data.get(key)
        if action=="variables":
            return f.json_text(data)

    def external(self, name, parts, engine):
        self.calls.append(["external", name, parts])
        if parts[0]=="fail":
            raise TagError("Error de prueba.")
        if name in ("attach","attachspoiler"):
            engine.add_file(b"abc",parts[1] if len(parts)>1 else "image.png",
                            spoiler=name.endswith("spoiler"),description=parts[2] if len(parts)>2 else None)
            return ""
        if name=="text":
            return '{"nested":{"text":"a|b"}}'
        return "svc:"+name

def render(source):
    random.seed(SEED)
    fake=Fake()
    engine=e.Engine(CTX,ARGS,fake.lookup,fake.storage,fake.external)
    try:
        result=dataclasses.asdict(engine.render(source))
        for file in result["files"]:
            file["data"]=list(file["data"])
    except TagError as exc:
        result=dict(error=str(exc),limit=isinstance(exc,e.LimitError))
    return [source,result,fake.calls,engine.steps,e.unsupported_functions(source)]

def tests():
    original={}
    for filename in ("engine","formatting","adaptation"):
        tree=ast.parse(Path(f"tests/test_{filename}.py").read_text())
        for node in tree.body:
            if isinstance(node,ast.FunctionDef) and node.name in {
                "test_syntax_matches_supported_notsobot_contract","test_notsobot_advanced_contracts",
                "test_latex_becomes_plain_unicode"}:
                original[node.name]=ast.literal_eval(node.decorator_list[0].args[1])
    return original

def scripts():
    for file in sorted(Path("examples").glob("*.json")):
        for tag in json.loads(file.read_text())["tags"]:
            yield tag["content"]
    for key,items in tests().items():
        if "latex" not in key:
            yield from (s for s,_ in items)
    typical = {
        "replace":"(?P<word>abc)|$<word>!|ABC abc","if":"A|~|a|then:sí|else:no",
        "iferror":"{math:1/0}|ok","foreach":"3|{get:idx}", "substring":"texto|2|4",
        "repeat":"4|ja","range":"-9|7","random":"-3|11","rnd":"-50|33","uuid":"7",
        "math":"1+2**3","includes":"a|b|a","type":"float|-3.4e2€|0","traversejson":'x|{"x":[1,2]}',
        "indexof":"é|👩‍💻é", "oneof":"banana|banane|tomate","markupurl":"a|https://example.test|b",
        "set":"x|hola","get":"__args","variables":"","settings":"foo|bar","tag":"3|uno dos",
        "choose":"a|b|c","min":"-1|2|0","max":"2|3|4","markuptime":"1700000000123|R",
        "unix":"2024-03-03T13:14:15+02:30","unixs":"2 hours ago","unixsnowflake":"123456789123456789",
        "embedjson":'{"title":"Hola {user}"}',"eval":r"\{user\}","evalsilent":"{ignore:{math:1/0}}",
        "setfilename":"1|example|md","getfilename":"1","args":"1|3","argssafe":"0|4"
    }
    for name in sorted(e.SUPPORTED_FUNCTIONS|e.UPSTREAM_FUNCTIONS):
        base=f.ALIASES.get(name,name)
        sample=typical.get(base, "clave|valor" if base in f.STORAGE_FUNCTIONS else
             "https://example.org/x|archivo.png|prueba" if base in f.SERVICE_FUNCTIONS else
             "<@43>" if base in e.USER_FUNCTIONS else "2")
        yield "{"+name+"}"
        for arg in [sample,"","???||", "-99999999999999999999999999999999999", "a\\|b|{arg:3}",
                    "💡{upper:á}|x", "fail","{set:seen|y}{text:x}", "{math:1/0}", "2|3|4"]:
            yield "{"+name+":"+arg+"}"
        yield "{"+name.upper()+":"+sample+"}"
        yield "{iferror:{"+name+":no}|falló}{get:seen}"
    for s in SPECIAL:
        for name in ("upper","lower","length","url","jsonify","reverse","markupquote","markupescape",
                     "args","get","type","user","ignore","evalsilent","foreach","choose","arg","iferror"):
            yield "{"+name+":"+s+"}"
        for other in SPECIAL[::3]:
            yield "{if:"+s+"|~|"+other+"|then:sí|else:no|finally:!}"
            yield "{oneof:"+s+"|perro|"+other+"|BARCO|perra|Árbol|hola}"
            yield "{set:x|"+s+"}{get:x|"+other+"}{variables}"
    for s in ["now","AHORA","ayer","hoy","mañana","yesterday","today","tomorrow","in 4 hours",
               "-1.2 days ago","+1.5 weeks","2 seconds ago","in 2 minutes ago","20240101","2024-W01-1",
               "2024-10-05","2000-02-29 10:20","2021-02-29","2020-01-01T10:20:30.123456-05:00",
               "1969-12-31T23:59:59.250Z","2021-03-14T12:00:00+05:30","2024-01-01T00:00:01.12345678",
               "Fri, 21 Nov 1997 09:55:06 -0600","Mon, 1 Jan 2024 12:34 PST","10-Jun-21 10:00:00 GMT",
               "Sun,06 Nov 1994 08:49:37 GMT","01 January 69 05:00:01","Jul 3, 2024 9:05 EST",
               "Fri Nov 21 09:55:06 1997","1 Jul 68 10.20.30+0200","1 Jan 2024 15:00 ABC","bad","0000-01-01"]:
        for n in ("unix","unixs"):
            yield "{"+n+":"+s+"}"
    for p in [r"(?P<n>abc)",r"(?<n>a)(bc)",r"(?<=a)b",r"(?i)(abc)",r"(.)\1",r"(?P<n>a)(?P=n)",
              r"(?P<n>a)\g<n>",r"\babc\b",r"(?=a)",r"(abc)?x",r"[a-z]+",r"\d+",r"[",r"(",r"abc$",r"^",r"",r"a*"]:
        for r in ["$$$&","$<n>/$<other>","$1:$2:$11:$01:$0",r"\1\g<n>","$`-$'","with:ok"]:
            yield "{replace:"+p+"|"+r+"|abc x ABC α aa 123 abc{newline}}"
    for n in range(1,38):
        yield "{upper:"*n+"ß"+"}"*n
        yield "{literal:"*n+"á"+"}"*(n-1)
        yield "{iferror:"*n+"{math:1/0}"+"|sí}"*n
    for scope in ["server","channel","user","global"]:
        yield ("{setS:a| 42 }{getS:a|{text:bad}}{variablesS}{deleteS:a}{getS:a|gone}").replace("S",scope)
    yield from [
        "{tag:loop}","{tag:missing}","{tag:id|{tagname}}/{tagname}/{args}","{tag:a}{tag:b}{tag:c}",
        "{iferror:{tag:key|\"}|{tagname}}","{set:x|a}{tag:1|dos}{get:x}","{get:__argsString}",
        "{user:STRASSE}/{userid:Ana}/{usernick:other}","{if:Straße|~|STRASSE|then:1}",
        "{get:__files}{filetext:á}{filetext:b}{setfilename:1|../🦀|md}{get:__files}",
        "{attach:a|foo.png|texto}{get:__files}","{attachtext:text}{exit:end}","{attach:x}{exitsilent:ok}",
        "{settings:x|a}{settings:Y|b}{get:__settings}{variables}",
        "{eval:{args}}","{eval:{ignore:{text:x}}}",r"\{user\}",r"\\{user}",r"\\\{user\}",r"\|{{user}}\}","{ a }",
        "{foreach:200|.}","{foreach:201|.}","{foreach:200|{repeat:501|x}}","{foreach:\"uno dos\"|{get:valuex}}",
        "{foreach:[1,true,null,1.5,1e-6]|{get:valuex}/}","{foreach:{\"x\":1,\"y\":[true]}|{variables}}",
        "{math:"+"1"*513+"}","{repeat:100001|x}","{repeat:100000|x}z","{repeat:100000|💡}x",
        "x"*100001,"{upper:a}"*450,"{upper:a}"*451,"{iferror:"+"{upper:a}"*450+"|fail}",
        "{evalsilent:"+"{upper:a}"*450+"}","{attachtext:a}"*11,"{embedjson:{}}"*11,
        "{attachtext:{repeat:600|😀}}","{set:"+"a"*65+"|x}","".join("{set:k%d|x}"%i for i in range(101)),
        "{replace:a|$'|{repeat:500|a}}","{replace:(a+)+$|x|"+"a"*20000+"!}",
        "{uuid:4} {uuid:7} {choose:uno|dos|tres} {random:-9|7}", "{exit:ok}{text:fail}",
        "antes{if:1|=|1|then:dentro{exitsilent:fin}}después","{traversejson:nested.text|{text:x}}",
        "{request:{\"json\":{\"q\":\"a|b\"}}}", "{edit:ponle gafas|{imagineurl:gato}}","{attach:{imagineurl:perro}}"
    ]
    yield r"{math:é|0|🙂|a,b,c|0.1|a\|b}"
    yield "{replaceregex:{audio{imagineurl7//2}}|x|abc}"
    yield "{replace:{description:a.b.0}|x|abc}"
    yield '{traversejson:x|{"x":[6.189700196426902e26,-5.960464477539063e-8]}}'
    yield "{iferror:{math:1/0+🙂}|recuperado}"
    yield "{REPLACEREGEX:a{2d<}|x|abc}"
    for a in ["0","1","-1","2","-3","-5.5","0.1","1.0","1e-9",".25","pi","e","10_000","0xFF","1e15","1e16"]:
        for op in ["+","-","*","/","//","%","^","**"]:
            for b in ["0","2","-1","-0.5","3.0","pi","13","1e17","0.1","-7"]:
                yield "{math:"+a+op+b+"}"
    for expr in ["1+" ,"2///3","(1+2)^2","2^3^2","1e-300**-2","9**999","1/0 + bad","1+1j","True",
                 "0x1F","0o17","0b101","-2**2","2**-2","3.14e+8","0**0","65535*65535","01","1e999",
                 "pi()","2**(2**20)","1<<2","__import__('os')","lambda:0","1,","x","1.0//0.1",
                 "9"*310,"-"*511+"1","("*201+"1"+")"*201,"1#comment"," 1","2 ** (3 - 1)","1_000.00",
                 "1e-320**-5", "(-1)**0.5","(1 - 5.0) % (-2.5)","[]","5@6","1 == 2"]:
        yield "{math:"+expr+"}"
    for expr in ["0x", "00", "0b2", "0_1", "00.12", "0b_1001", "0O_12", "123_", "1__2",
                 "1.e2", ".e1", "2e+3", "5.e-3", "1_0.1_2e-1_0", "1e-999", "2j", "1..2",
                 "1e", "1e--2", "3**", "4***2", "-", "--", "5+", "pi + -e", "3^^2", "2(3)",
                 "3...4", "(2,)", "2 and 3", "5 != 4", "1 is 1", "0//0", "-0.00", "-0.**-2",
                 "math.pi", "pi.real", "PI", "π", "ｐｉ", "ℯ", "ⅇ", "０", "١", "∞", "𝜋",
                 "2 # pow", "1 +\n2", "(1+\n2)", "(1 2)", "2\n3", "'2'", "('hi')", "sin(pi)",
                 "max(0,1)", "0x1.fp1", "3 if 1 else 0", "1e-320 / 0.1", "-1.0//1e-320",
                 "10**10000", "(-4)**-0.5", "1e-320**-1", "-0.0**0", "1**1e99", "1.0 / 1e-320",
                 "999999999999999", "1000000000000000", "1000000000000001", "9007199254740993",
                 "((2**12)**12)**0", "1//-0.1", "1.0000000000000001+1e-20", "0o1000", "1\\\n+2"]:
        yield "{math:"+expr+"}"
    for value in ["+1_2","-1_2", "1__2","1_.2","1_2.3_4","٠١٢٣","１２３","٠","١٢.٣","1e+10",
                  "1.5e32","-0.0","inf","Infinity","-Infinity","NaN","nan","1e333","10e-7","1.0e-999",
                  "1\x1c", "1 2", "1.0junk","+.5", "-0.0001","0x1f", "123456789101112131415161718192021"]:
        for name in ["sin", "cos", "abs", "tan","min","max","arg","args","random","markuptime","unixsnowflake"]:
            yield "{"+name+":"+value+"}"
        for kind in ["number","float"]:
            yield "{type:"+kind+"|"+value+"|0}"
    for path in ["","a", "a.b", "a[0]", "a[1][0]", "a['b']", 'a["b"]', "a.0", "a.01", "a.b.c", "[0]", "[1]", "a[٠]"]:
        for obj in ['{"a":[false,[1.234e-5,0.0]]}', '{"a":{"b":null}}', '[1.0,-0.0,1e32,1e-6]',
                    '{"a":{"b":{"c":"a|b"}}}', '{"a":123456789101112131415161718192021}',
                    '{"a":1e320}', '{"a":NaN}', '{"a":-0}', '{"a":true}', '{"a":-Infinity}']:
            yield "{traversejson:"+path+"|"+obj+"}"
    for p in [r"\h+",r"\H",r"\v",r"\Z",r"\z",r"\p{L}+",r"\s+",r"\w+",r"\b",r"\B",r"\d+",
              r"a*?",r".*?",r"a?",r"(a?)",r"(?m)$",r"(?P<w>\w+)\1", r"(?P<x>a)\g<x>",r"(?-i)a",
              r"(?<=a+)b",r"(?<!x)y", r"(?>abc)", r"(?:a\|b)",r"[a-z]+",r"(?s:.)",r"(?i:ab)",
              r"(?P<n>abc)(?P=n)",r"(?P<n>abc)\g<1>",r"(?P<n>abc)\1", r"(abc)\g<1>",r"[[:alpha:]]+"]:
        for text in ["abcaBC", "AA aA aa ß SS  Añ\t\v{newline}", "👩🏽‍💻漢字 اَلْعَرَبِيَّةُ é", "23 ٤", ""]:
            yield "{replace:"+p+"|[$&]|"+text+"}"
    for challenge in ["a","A","á","ñ","hola","test","mañana","🍰","a"*201]:
        rng=random.Random(42)
        for _ in range(45):
            choices=["".join(rng.choices("abcdeéñABCD🍰holmnÑt",k=rng.randrange(1,12))) for _ in range(12)]
            yield "{oneof:"+challenge+"|"+"|".join(choices)+"}"
    rnd=random.Random(23)
    for _ in range(600):
        yield "".join(rnd.choices(["{","}","\\","\\|","a","ñ","😺","{user}","{upper:","{set:x|","|","{get:x}","{arg:1}","{text:","{note:","{iferror:"],k=rnd.randrange(2,20)))

def formatting():
    values=tests()["test_latex_becomes_plain_unicode"]
    for s in [s for s,_ in values]+["\\"+k for k in sorted(set(fmt.GREEK)|set(fmt.SYMBOLS)|fmt.FUNCTIONS)]+[
        r"\frac{a}{\sqrt[3]{x^2}}",r"\boxed{\hat{x}_0 \in \mathbb{N}}",r"\int_0^1 f(x)\,dx",
        "a_b c^2","e\u0301","$$","$5 y $10","`a_b`","\\(y_1\\)", "😎","a<br/>b","## Hola ##",
        "x|y\n|--|--|\n1|2\n\n\nfin","---\n## Uno\n***\nDos","```\n$x^2$\n```",r"\foo{a}\bar y"]:
        for text in [s,"$"+s+"$","\\["+s+"\\]","A \\("+s+"\\) y `"+s+"`", "### Título\n$$"+s+"$$\n---\n"]:
            yield [text,fmt.format_discord(text),fmt.tidy(text),fmt.math_to_text(text),fmt.unlatex(text)]

if __name__=="__main__":
    with patch.object(f,"datetime",Clock),patch.object(f.time,"time",lambda:NOW),patch.object(
        uuid,"uuid4",lambda:uuid.UUID(int=random.getrandbits(128),version=4)):
        rows=[render(source) for source in dict.fromkeys(scripts())]
    assert len(rows)>=5000
    write("scripts.json",dict(context=CTX,arguments=ARGS,seed=SEED,now=NOW,child=CHILD,cases=rows))
    write("original.json",tests())
    # Los dos analizadores también reciben texto generado por otros tags.
    # Probarlos directamente permite incluir llaves sin pareja y espacios iniciales.
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", SyntaxWarning)
        direct = [boundaries.oracle(expr, None) for expr in boundaries.MATH + [
            "(((.25**0b_10)**3.0)**2)", "2.9802322387695312e-08", "-5.684341886080802e-14",
            "lambda x,x: x", "f(a=1,a=2)", "1/0+f(a=1,a=2)", "1#\\\n ", "1\\\n ",
            "(pi)", "(ℯ) # =", "pi # lambda", "λ # π", "é🙂",
            "*a", "1,*a", "(*a,)", "[*a]", "3\n ", " \t\n1#x", "x𞅆1", "1+𘰷1",
            "1#"+"("*201, "'"+"("*201+"'", "(1+\n2)", "1\\\n+2", "1\n #🙂",
        ]]
    for pat in boundaries.REGEX + [
        "(?i:{2})", "(?P<name>{2})", "(?#hola {imagen})a", "(?x)a # {imagen}",
        r"\N", r"\g<0>", r"(\1)", r"(\g<1>)", r"\x61{d}", "x|{i,i<}",
        "[[:digit:]]", "[[:space:]]", "[[:alnum:]]", "[[:punct:]]", "[a&&b]", "[a--b]",
        "(?:{1})", "a{e}a", "a{e,s}", "a{e<=1}", "a{s<2}", "a{d<=1}", "a{i<=1}",
        "a{e<=0}", "a{1s<}", "a{d1}", "a{e,xx}", "a{e<}", "a{1}{2}", "a??+",
        "(?=a)?b", "(?<=a){2,}", "$?", "(?)a", r"\b{x}", r"\01", r"[\1]",
        r"\g1", r"\p?", r"\p{Emoji}", r"\x{2}", r"\<", r"\m", r"\M", r"\{i\}",
    ]:
        for text in ["bbaaa\n", "{image}a{1,}", "é🙂0\t\x01g1p<"]:
            direct.append(boundaries.oracle(pat, text))
    for pat in ["a{e<=1}b", "a{i<=1}b", "a{e<=2}b", "a{s,d}a"]:
        for text in ["acb", "ccb", "caab", "a", "aaab"]:
            direct.append(boundaries.oracle(pat, text))
    write("boundaries.json", direct)
    rows2=list(formatting())
    write("formatting.json",rows2)
    shlex=[]
    for text in SPECIAL+['a "b c"','""',"''", "hola' qué' tal",r'"\q\\a\""',r"a\ b","\\","'","a''b", "a\u00a0b"]:
        try:
            result=e.argument_list(text)
        except TagError as exc:
            result=str(exc)
        shlex.append([text,result])
    write("arguments.json",shlex)
    print(len(rows),"scripts,",len(rows2),"formatos,",len(shlex),"argumentos")

