"""Casos de services.py y tablas de CPython 3.13. Ejecutar desde python-ref."""
import html.entities
import ipaddress
import json
import sys
import unicodedata
from pathlib import Path

sys.path.insert(0, str(Path.cwd()))
from tagbot.services import Download, HTMLText, discord_media_key, is_public_address, signature_expiry

root = Path("../crates/tagbot-net")


def save(name, rows):
    lines = [json.dumps(row, ensure_ascii=False) for row in rows]
    (root / "tests/golden" / f"{name}.json").write_text("[\n" + ",\n".join(lines) + "\n]\n")
    print(name, len(lines))


ips = set("""
127.0.0.1 10.0.0.1 100.81.172.1 169.254.169.254 ::1 ::ffff:127.0.0.1 fc00::1
224.0.0.1 8.8.8.8 ::8.8.8.8 ::127.0.0.1 127.1 127 2130706433 0x7f000001
0177.0.0.1 008.8.8.8 01.2.3.4 256.1.1.1 1.2.3.4. localhost fe80::1%eth0
2606:4700:4700::1111%3 8.8.8.8%10 [::1] 2001:::1 １２７.０.０.１ 1.2.3.4:80
""".split()) | {"", " 8.8.8.8", "8.8.8.8\n", "::%", "%", "💻"}
for cls in (ipaddress.IPv4Address, ipaddress.IPv6Address):
    c = cls._constants
    ranges = c._private_networks + c._private_networks_exceptions + [c._multicast_network]
    ranges += [c._public_network] if cls is ipaddress.IPv4Address else c._reserved_networks
    for net in ranges:
        for end in (net.network_address, net.broadcast_address):
            for n in (-1, 0, 1):
                try:
                    ip = cls(int(end) + n)
                except ValueError:
                    continue
                ips.update([str(ip), ip.exploded.upper(), f"{ip}%eth0"])
                if ip.version == 4:
                    ips.update([f"::{ip}", f"::ffff:{ip}", f"64:ff9b::{ip}",
                                str(ipaddress.IPv6Address(f"::ffff:{ip}"))])
save("addresses", [(ip, is_public_address(ip)) for ip in sorted(ips)])

base = "cdn.discordapp.com/attachments/1/2/gato.png"
urls = {"", "?", "?ex=1", "/?ex=42", "a?ex=ff#?ex=0", "http://example.org/"}
for host in ["cdn.discordapp.com", "media.discordapp.net", "CDN.DiscordApp.com:443",
             "u:p@media.discordapp.net", "cdn.discordapp.com.", "cdn.discordapp.com.invalid",
             "example.org", "cdn.discordapp.com:bad", "cdn.discordapp.com@evil.io"]:
    for scheme in ["https://", "http://", "ftp://", "//", "", " \tHTTPS://"]:
        for path in ["/attachments/1/2/gato.png", "/attachments/", "/Attachments/1",
                     "/attachments", "/attachments/../a%2Fb/ña🎯", "/x/attachments/a"]:
            for suffix in ["", "?ex=ffffffff&is=1&hm=nuevo", "?height=50&width=20&ex=01#abc"]:
                urls.add(scheme + host + path + suffix)
for query in ["ex=1&is=2&hm=abc", "ex=2&is=3&hm=def", "%65x=f&%68m=1&is=0", "EX=1&HM=2",
              "ex=&ex=3&ex=abc", "ex=badhex", "ex=0Xfa", "ex=-A", "ex=%2B1f", "ex=+f+",
              "ex=1_2", "ex=0x_a", "ex=__9", "ex=１２f", "ex=٤٢", "ex="+"f"*260,
              "ex=123456789123456789", "ex=1;is=2", "a&=a&&b=&a=1", "x=a+b&x=a%20b&x=a%2Bb",
              "width=300&height=42&width=100", "emoji=🍇&%20=ñ&س=ד&n=é", "q=~*%a&x=/?:@!$",
              "s=%FF%ae&%FF=2", "ex=1#&width=4", "a=a\nb&x=%09", "hm=abc&is=xyz&ex=12"]:
    urls.add("https://" + base + "?" + query)
save("urls", [(u, discord_media_key(u), signature_expiry(u)) for u in sorted(urls)])

samples = {"", "<", "<!", "a < b > c", "<p>Hola &amp; mundo</p><script>secret()</script><div>Otro</div>",
           "A<!--a > b -- >B", "a<!--broken", "a<![CDATA[<p>foo]]>b", "x<?foo>y", "a <unfinished",
           "<script>1 <script>2</script>3</script>4", "<style><p>t</style >x", "x<script />y",
           "a<script src=x/>b", "<div title='1>2'>hi", "<ul><li>a<li>b</ul>", "a<BR />b",
           "x<script>abc</ script >ok", "a\r\nb\r\t c\x00", "<!DOCTYPE html><html>texto",
           "&#x; &notit; &copy! &bogus; &amp;lt; &notin; &#xD800; &#x110000; &#x80; &#11;"}
for tag in "script style p div br li h1 h2 h3 h4 ul pre code table tr td a textarea title noscript b span".split():
    for text in ["Hola &amp; mundo", "🧉 café é مرحبا עברית", " \n\t  a   b  ", "<p>uno<br/>dos",
                 "&#x1f63a; &nbsp; &aacute;", "<style>x</style>fin", "<b x='>'>¡sí!", "x &incompleta"]:
        samples.add(f"antes<{tag.upper()} data-x='>'>{text}</{tag}>después")
        samples.add(f"<{tag}>{text}")
for n in [*range(161), 0xFDD0, 0xFFFE, 0x1FFFF, 0x10FFFF, 0x110000]:
    samples.add(f"&#{n}; / &#x{n:x};")
for name in html.entities.html5:
    samples.add(f"&{name}<b>!")

def parse(s):
    parser = HTMLText()
    parser.feed(s)
    return "".join(parser.output)

save("html", [(s, parse(s)) for s in sorted(samples)])

# Tabla de html.unescape y bloques de dígitos que acepta int(cadena, 16).
def rust(s):
    return '"' + "".join(f"\\u{{{ord(ch):x}}}" for ch in s) + '"'

lines = ["//! services.py — tablas de CPython generadas por tools/golden/net_services.py.",
         "#[rustfmt::skip]", "pub static ENTITIES: &[(&str, &str)] = &["]
for name, value in sorted(html.entities.html5.items()):
    lines.append(f'    ("{name}", {rust(value)}),')
zeros = [n for n in range(128, 0x110000) if unicodedata.decimal(chr(n), None) == 0]
lines += ["];", "#[rustfmt::skip]", f"pub static ZEROS: &[u32] = &{zeros};"]
(root / "src/tables.rs").write_text("\n".join(lines) + "\n")



def decoded(label, body):
    return [label, list(body), Download(body, "", 200, {}, "text/plain", label).text()]


downloads = []
for label in ["utf-8", "UTF8", "UTF-8-sig", "ascii", "latin_1", "ISO-8859-1", "windows-1252",
              "cp1252", "unknown", "utf-16", "utf-16-le", "utf-16-be", "utf-32", "utf-32-le", "utf-32-be"]:
    for data in [b"", b"\xef\xbb\xbfHola", b"Espa\xf1ol", b"\xfe\xff\x00x", b"\x80\x81\x9d\xe9", bytes(range(256))]:
        downloads.append(decoded(label, data))
    if label != "unknown":
        downloads.append(decoded(label, "¡Hola, café! 🐈 العربية".encode(label, errors="replace")))
save("downloads", downloads)
