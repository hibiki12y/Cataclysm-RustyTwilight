# Web fonts

BN draws its interface with `data/font/Terminus.ttf` and takes missing glyphs
from `data/font/unifont.ttf`. The browser gets the same two fonts as WOFF2.
`unifont-ko.woff2` holds only Hangul and symbols, because the whole font is 12 MB.

Terminus uses the SIL Open Font License 1.1. GNU Unifont uses the GPL 2 or later
with the font embedding exception. Create the files again with fontTools:

```sh
pyftsubset data/font/Terminus.ttf --unicodes='*' --flavor=woff2 \
  --output-file=crates/crt/web/fonts/terminus.woff2
pyftsubset data/font/unifont.ttf --flavor=woff2 --layout-features='' \
  --unicodes='U+1100-11FF,U+2000-26FF,U+3000-303F,U+3131-318E,U+AC00-D7A3,U+FF00-FFEF' \
  --output-file=crates/crt/web/fonts/unifont-ko.woff2
```
