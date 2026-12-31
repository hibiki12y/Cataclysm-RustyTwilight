# Building UDP tileset

UndeadPeople-style unpacked tilesets are composed with the tileset tool in Cataclysm: Bright Nights
(the Deno script is no longer bundled in this repository).

Links:

- Unpacked tileset repository: <https://github.com/Theawesomeboophis/UndeadPeopleUnpacked>
- Project Discord: <https://discord.gg/ftgMS5Rcsd>

The old `compose.py` setup used Python, Libvips, and pyvips. Those links are kept for historical
reference only: <https://www.python.org/downloads/>,
<https://github.com/libvips/build-win64-mxe/releases>,
<https://www.architectryan.com/2018/03/17/add-to-the-path-on-windows-10/>.

## Setup

1. Get an unpacked tileset repository.
2. Pack it using the Cataclysm: Bright Nights tileset tool, pointing at the unpacked tileset
   directory as input and your desired output directory.

The first path is the unpacked tileset root. It should contain files such as `tileset.txt`,
`tile_info.json`, and `pngs_*` directories. The second path is where the composed `tile_config.json`
and tilesheet PNG files will be written.

For more detail, see [Tilesets](tileset.md#tileset-tools).
For small checks in a browser, see the [Tileset Web Tool](tileset_web_tool.md).
