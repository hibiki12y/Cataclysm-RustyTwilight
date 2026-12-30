#!/bin/sh
# tile-pictures.sh FOLDER...: put a smaller lossless WebP beside each PNG tile
# sheet. The web client loads it and takes the PNG when it cannot. The PNG
# stays, because the sizes come from it and other clients need it.
set -eu

convert() {
    png=$1
    webp=${png%.png}.webp
    # WebP keeps an ICC profile, but no gamma. Leave a sheet with a gamma alone
    # that no sRGB mark overrides, because a browser would show other colors.
    if head -c 4096 "$png" | grep -aq gAMA && ! head -c 4096 "$png" | grep -aqE 'sRGB|iCCP'; then
        return
    fi
    # -exact keeps the colors of clear pixels, which a color key can ask for.
    cwebp -quiet -lossless -exact -z 9 -metadata icc "$png" -o "$webp"
    if [ "$(wc -c < "$webp")" -ge "$(wc -c < "$png")" ]; then rm "$webp"; fi
}

if [ "$1" = --one ]; then
    convert "$2"
    exit
fi
find "$@" -type f -name '*.png' -print0 |
    xargs -0 -r -n 1 -P "$(nproc)" "$0" --one
chmod -R a+rX "$@"
