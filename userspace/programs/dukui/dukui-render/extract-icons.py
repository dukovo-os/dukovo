#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""Makes the system icon set (section 15.5 of the DukUI design) from the
design specification's sprite.

    python3 userspace/programs/dukui/dukui-render/extract-icons.py \
        SPEC.html NOTO_SANS_DIR

SPEC.html is dukovo-design-spec-v1.8.html, whose sprite holds 188
`<symbol>`s. NOTO_SANS_DIR holds NotoSans-Regular.ttf and
NotoSans-Bold.ttf, the files the noto-sans port installs (version 2.015).
This writes, to the `icons` folder beside it, one standalone SVG for each
symbol and `index.toml`, which names each icon, says what it shows and
lists keywords to find it by, the size it is drawn for and whether it
mirrors in a right-to-left window.

Each SVG holds only what its symbol draws: the symbols it reuses are
copied in, the gradients it paints with are written into its `defs`, and
the letters of its `<text>` are outlined to paths with the Noto Sans face
that the sprite names (the one Georgia `Aa` of the font icon is set in
Noto Sans Regular, so the set needs no font). A symbol that paints with
`currentColor` gets the neutral gray `#4A5562` as its `color`. Letters
take each glyph's advance from the face and are not kerned.

The icons are the sprite's drawings as they are; a change to the sprite
is a new version of the specification, and this script runs again on it.
The few of `OWN` are not in the sprite: their files in the folder are what
they are drawn in, which this leaves as they are and names in the index.
It needs Python 3 and fontTools (`pip install fonttools`).
"""

import os
import re
import sys
import xml.etree.ElementTree as ElementTree

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

SPDX = """<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->
"""

# What `currentColor` is where an icon is drawn without a tint.
DEFAULT_COLOR = "#4A5562"

# Each sprite symbol's ID, the icon's name, what it shows and its keywords.
# Names follow the freedesktop Icon Naming Specification where it names the
# thing, and are the set's own words elsewhere.
ICONS = [
    ('c-folder', 'folder', 'A closed manila folder', 'directory files'),
    ('c-folder-pics', 'folder-pictures', 'A folder with a photograph leaning out of it', 'pictures photos images directory'),
    ('c-doc', 'text-x-generic', 'A page of plain text lines', 'text document txt'),
    ('c-pdf', 'application-pdf', 'A document page for PDF files', 'pdf document'),
    ('c-sheet', 'x-office-spreadsheet', 'A document page for spreadsheets', 'spreadsheet table ods xlsx csv'),
    ('c-pic', 'image-x-generic', 'A picture of a landscape', 'image picture png jpeg webp avif'),
    ('c-music', 'music', 'A musical note for music', 'audio songs'),
    ('c-computer', 'computer', 'A desktop computer', 'pc machine'),
    ('c-terminal', 'utilities-terminal', 'A terminal window with a prompt', 'console shell command line'),
    ('c-globe', 'web-browser', 'A globe for the web browser', 'internet web'),
    ('c-settings', 'preferences-system', 'A cog for the settings', 'settings configuration options'),
    ('c-trash', 'user-trash', 'An empty trash bin', 'delete recycle bin'),
    ('c-user', 'avatar-default', "A person's head and shoulders", 'user account profile person'),
    ('c-server', 'network-server', 'A rack server', 'host machine'),
    ('c-disk', 'drive-harddisk', 'A hard disk drive', 'storage volume'),
    ('c-net', 'network-workgroup', 'Computers joined by a network', 'network lan'),
    ('c-log', 'text-x-log', 'A page of log lines with green, amber and red dots', 'log journal events'),
    ('c-update', 'system-software-update', 'A green ball with a circular arrow', 'update refresh upgrade'),
    ('c-media', 'applications-multimedia', 'A media player', 'video audio player'),
    ('c-editor', 'accessories-text-editor', 'A text editor', 'edit write notes'),
    ('c-shield', 'shield', 'A shield for changes that need permission', 'administrator security permission'),
    ('c-info', 'dialog-information', 'A blue ball with the letter i', 'information notice'),
    ('c-warn', 'dialog-warning', 'A yellow warning sign', 'caution alert'),
    ('c-error', 'dialog-error', 'A red ball for an error', 'failure problem'),
    ('c-copy', 'folder-copy', 'A folder with an arrow pointing out of it', 'copy transfer progress'),
    ('m-back', 'arrow-previous', 'A white arrow pointing back, for a colored button', 'left return'),
    ('m-fwd', 'arrow-next', 'A white arrow pointing forward, for a colored button', 'right continue'),
    ('m-search', 'search', 'A magnifying glass', 'find lens'),
    ('m-net', 'network-signal', 'Four rising bars of signal strength', 'signal bars connection'),
    ('m-bell', 'notifications', 'A bell for notifications', 'alerts messages'),
    ('m-vol', 'audio-volume-high', 'A speaker with sound waves', 'sound loud'),
    ('m-health', 'shield-check', 'A shield with a check mark', 'health protected secure'),
    ('m-up', 'chevron-up', 'A chevron pointing up', 'collapse arrow'),
    ('m-arrow', 'command-arrow', 'An arrow pointing on, for a command link', 'next proceed'),
    ('m-views', 'views', 'Four small blue squares', 'windows tiles overview'),
    ('m-pane', 'preview-pane', 'A window with a pane on its right side', 'preview details layout'),
    ('m-help', 'help-about', 'A blue ball with a question mark', 'question support'),
    ('f-rich', 'x-office-document', 'A document page for word-processor files', 'document odt docx word'),
    ('f-md', 'text-markdown', 'A document page for Markdown', 'markdown md text'),
    ('f-rtf', 'text-rtf', 'A document page for rich text', 'rtf formatted text'),
    ('f-slides', 'x-office-presentation', 'A document page for slide shows', 'presentation slides odp pptx'),
    ('f-epub', 'application-epub-zip', 'A document page for e-books', 'book ebook epub reader'),
    ('f-svg', 'image-svg-xml', 'A document page for vector images', 'vector drawing svg'),
    ('f-raw', 'image-raw', 'A document page for camera photographs', 'raw jxl camera photo'),
    ('f-audio', 'audio-x-generic', 'A document page for sound files', 'audio ogg flac mp3 opus music'),
    ('f-video', 'video-x-generic', 'A document page for video files', 'video webm mkv av1 movie'),
    ('f-playlist', 'audio-playlist', 'A document page for playlists', 'playlist m3u songs'),
    ('f-font', 'font-x-generic', 'A document page showing the letters Aa', 'font typeface ttf otf woff'),
    ('f-cal', 'text-calendar', 'A document page for calendar events', 'calendar event ics'),
    ('f-vcard', 'text-vcard', 'A document page for contact cards', 'contact vcard vcf'),
    ('f-mail', 'message-rfc822', 'A document page for email messages', 'email message eml'),
    ('f-html', 'text-html', 'A document page for HTML', 'web page html'),
    ('f-css', 'text-css', 'A document page for CSS', 'style sheet css'),
    ('f-js', 'text-x-javascript', 'A document page for JavaScript', 'javascript js source'),
    ('f-ts', 'text-x-typescript', 'A document page for TypeScript', 'typescript ts source'),
    ('f-json', 'application-json', 'A document page for JSON', 'json data'),
    ('f-xml', 'text-xml', 'A document page for XML', 'xml markup data'),
    ('f-yaml', 'text-x-yaml', 'A document page for YAML', 'yaml data configuration'),
    ('f-toml', 'text-x-toml', 'A document page for TOML', 'toml data configuration'),
    ('f-rs', 'text-x-rust', 'A document page for Rust source', 'rust rs source code'),
    ('f-py', 'text-x-python', 'A document page for Python source', 'python py source code'),
    ('f-c', 'text-x-csrc', 'A document page for C source', 'c source code'),
    ('f-cpp', 'text-x-c++src', 'A document page for C++ source', 'c++ cpp source code'),
    ('f-h', 'text-x-chdr', 'A document page for C headers', 'header h source code'),
    ('f-go', 'text-x-go', 'A document page for Go source', 'go golang source code'),
    ('f-java', 'text-x-java', 'A document page for Java source', 'java source code'),
    ('f-kt', 'text-x-kotlin', 'A document page for Kotlin source', 'kotlin kt source code'),
    ('f-swift', 'text-x-swift', 'A document page for Swift source', 'swift source code'),
    ('f-rb', 'text-x-ruby', 'A document page for Ruby source', 'ruby rb source code'),
    ('f-php', 'text-x-php', 'A document page for PHP source', 'php source code'),
    ('f-lua', 'text-x-lua', 'A document page for Lua source', 'lua source code'),
    ('f-sh', 'text-x-script', 'A document page for shell scripts', 'shell script sh command'),
    ('f-sql', 'text-x-sql', 'A document page for SQL', 'sql query database'),
    ('f-wasm', 'application-wasm', 'A document page for WebAssembly', 'wasm webassembly binary'),
    ('f-diff', 'text-x-patch', 'A document page for patches', 'diff patch changes'),
    ('f-make', 'text-x-makefile', 'A document page for build files', 'build make cargo makefile'),
    ('f-git', 'text-x-git', 'A document page for Git files', 'git ignore version control'),
    ('f-exe', 'application-x-executable', 'A document page for programs', 'program executable run'),
    ('f-lib', 'application-x-sharedlib', 'A document page for shared libraries', 'library so shared object'),
    ('f-bundle', 'package-x-bundle', 'A document page for app bundles', 'app bundle application'),
    ('f-pkg', 'package-x-generic', 'A document page for packages', 'package port tarball'),
    ('f-zip', 'application-zip', 'A document page for archives', 'archive zip 7z tar zst compressed'),
    ('f-iso', 'application-x-cd-image', 'A document page for disc images', 'iso img disc image'),
    ('f-db', 'application-x-sqlite3', 'A document page for databases', 'database sqlite data'),
    ('f-conf', 'text-x-config', 'A document page for settings files', 'settings configuration conf ini'),
    ('f-cert', 'application-certificate', 'A document page for certificates', 'certificate pem crt trust'),
    ('f-key', 'application-pgp-keys', 'A document page for keys', 'key ssh gpg pgp secret'),
    ('f-link', 'application-x-desktop', 'A document page for shortcuts', 'shortcut desktop entry launcher'),
    ('f-unknown', 'application-octet-stream', 'A document page with a question mark', 'unknown type binary'),
    ('f-torrent', 'application-x-bittorrent', 'A document page for torrents', 'torrent download peer'),
    ('d-open', 'folder-open', 'An open manila folder', 'directory files'),
    ('d-docs', 'folder-documents', 'A folder for documents', 'documents directory'),
    ('d-music', 'folder-music', 'A folder for music', 'music songs directory'),
    ('d-videos', 'folder-videos', 'A folder for videos', 'videos movies directory'),
    ('d-downloads', 'folder-download', 'A folder for downloads', 'downloads directory'),
    ('d-desktop', 'user-desktop', 'A folder for the desktop', 'desktop directory'),
    ('d-home', 'user-home', "A folder for a person's home", 'home directory'),
    ('d-code', 'folder-code', 'A folder for code, marked with angle brackets', 'code source projects directory'),
    ('d-public', 'folder-publicshare', 'A folder for what is shared with others', 'public shared directory'),
    ('d-templates', 'folder-templates', 'A folder for templates', 'templates directory'),
    ('d-network', 'folder-remote', 'A folder on another computer', 'network remote directory'),
    ('d-snap', 'folder-snapshots', 'A folder for snapshots', 'snapshots history directory'),
    ('d-trash-full', 'user-trash-full', 'A trash bin with things in it', 'delete recycle bin full'),
    ('v-laptop', 'computer-laptop', 'A laptop', 'notebook computer'),
    ('v-ssd', 'drive-harddisk-solidstate', 'An NVMe or solid-state drive', 'ssd nvme flash storage'),
    ('v-usb', 'drive-removable-media-usb', 'A USB flash drive', 'usb stick removable'),
    ('v-sd', 'media-flash-sd', 'An SD card', 'sd card memory flash'),
    ('v-disc', 'media-optical', 'An optical disc', 'cd dvd bluray disc'),
    ('v-phone', 'phone', 'A phone', 'mobile smartphone'),
    ('v-tablet', 'tablet', 'A tablet', 'slate touch'),
    ('v-camera', 'camera-photo', 'A camera', 'photograph picture'),
    ('v-printer', 'printer', 'A printer', 'print paper'),
    ('v-scanner', 'scanner', 'A scanner', 'scan paper'),
    ('v-keyboard', 'input-keyboard', 'A keyboard', 'keys typing'),
    ('v-mouse', 'input-mouse', 'A mouse', 'pointer click'),
    ('v-headphones', 'audio-headphones', 'Headphones', 'audio listen'),
    ('v-speaker', 'audio-speakers', 'Speakers', 'audio sound'),
    ('v-mic', 'audio-input-microphone', 'A microphone', 'audio record voice'),
    ('v-webcam', 'camera-web', 'A webcam', 'video camera'),
    ('v-gamepad', 'input-gaming', 'A game controller', 'gamepad play joystick'),
    ('v-battery', 'battery', 'A battery', 'power charge'),
    ('v-wifi', 'network-wireless', 'A Wi-Fi signal', 'wifi wireless network'),
    ('v-bt', 'bluetooth', 'The Bluetooth mark', 'bluetooth wireless devices'),
    ('v-router', 'network-router', 'A router', 'network gateway modem'),
    ('v-nas', 'network-storage', 'A network storage box', 'nas storage server'),
    ('a-photos', 'photos', 'The Photos app', 'pictures gallery images'),
    ('a-calc', 'accessories-calculator', 'The Calculator app', 'calculator math numbers'),
    ('a-clock', 'clock', 'The Clock app', 'time alarm timer'),
    ('a-disks', 'disks', 'The Disks app', 'drives partitions storage'),
    ('a-pdfv', 'document-viewer', 'The PDF viewer app', 'pdf reader documents'),
    ('a-archive', 'archive-manager', 'The Archive manager app', 'zip unpack compress'),
    ('a-sysmon', 'utilities-system-monitor', 'The System monitor app', 'processes performance cpu memory'),
    ('a-store', 'software-store', 'The Store app', 'apps install software'),
    ('a-help', 'help-browser', 'The Help app', 'manual support documentation'),
    ('a-mail', 'internet-mail', 'The Mail app', 'email messages inbox'),
    ('a-calendar', 'office-calendar', 'The Calendar app', 'dates events schedule'),
    ('a-contacts', 'x-office-address-book', 'The Contacts app', 'people address book'),
    ('a-notes', 'notes', 'The Notes app', 'notes memo write'),
    ('a-paint', 'paint', 'The Paint app', 'draw picture brush'),
    ('a-screenshot', 'screenshot', 'The Screenshot app', 'capture screen picture'),
    ('a-backup', 'backup', 'The Backup app', 'copy restore history'),
    ('a-firewall', 'firewall', 'The Firewall app', 'network security protect'),
    ('a-users', 'system-users', 'The Users app', 'accounts people'),
    ('a-ai', 'nebix-app', 'The Nebix app, a purple ball with a four-pointed spark', 'nebix spark ask voice local'),
    ('a-access', 'accessibility', 'The Accessibility app', 'access assistive screen reader'),
    ('e-lock', 'emblem-locked', 'A padlock badge for locked or private things', 'locked private padlock'),
    ('e-link', 'emblem-symbolic-link', 'An arrow badge for shortcuts and links', 'shortcut link'),
    ('e-shared', 'emblem-shared', 'A badge for things shared on the network', 'shared network'),
    ('e-sync', 'emblem-synchronizing', 'A badge for syncing or copying', 'sync copying progress'),
    ('e-fav', 'emblem-favorite', 'A star badge for favorites', 'favorite star starred'),
    ('e-ro', 'emblem-readonly', 'A red badge for read-only things with no access', 'read-only no access'),
    ('e-new', 'emblem-new', 'A green plus badge for new things', 'new added'),
    ('e-snap', 'emblem-snapshots', 'A badge for things that have snapshots', 'snapshots history'),
    ('s-ok', 'dialog-success', 'A green ball with a check mark', 'success done correct'),
    ('s-question', 'dialog-question', 'A blue ball with a question mark', 'question ask'),
    ('s-blocked', 'dialog-blocked', 'A red ball with a bar across it', 'blocked refused forbidden'),
    ('a-back', 'go-previous', 'A blue ball with an arrow pointing back', 'back left'),
    ('a-fwd', 'go-next', 'A blue ball with an arrow pointing forward', 'forward right'),
    ('a-up', 'go-up', 'A folder with an arrow pointing up', 'up parent folder'),
    ('a-refresh', 'view-refresh', 'A circular arrow', 'refresh reload'),
    ('a-home', 'go-home', 'A house', 'home start'),
    ('a-search', 'edit-find', 'A magnifying glass', 'search find lens'),
    ('a-newfolder', 'folder-new', 'A folder with a plus', 'new folder create'),
    ('a-cut', 'edit-cut', 'Scissors', 'cut scissors'),
    ('a-copy', 'edit-copy', 'Two pages', 'copy duplicate'),
    ('a-paste', 'edit-paste', 'A clipboard', 'paste clipboard'),
    ('a-delete', 'edit-delete', 'A red cross for deleting', 'delete remove trash'),
    ('a-rename', 'edit-rename', 'A text box with a pencil', 'rename name'),
    ('a-props', 'document-properties', 'A page of lines with a check mark', 'properties details info'),
    ('a-undo', 'edit-undo', 'A curved arrow pointing back', 'undo revert'),
    ('a-redo', 'edit-redo', 'A curved arrow pointing forward', 'redo repeat'),
    ('a-open', 'document-open', 'An open folder with an arrow', 'open load'),
    ('a-save', 'document-save', 'A tray with an arrow pointing down into it', 'save store'),
    ('a-print', 'document-print', 'A printer', 'print paper'),
    ('a-share', 'share', 'A tray with an arrow pointing up out of it', 'share send'),
    ('a-zoomin', 'zoom-in', 'A magnifying glass with a plus', 'zoom enlarge bigger'),
    ('a-zoomout', 'zoom-out', 'A magnifying glass with a minus', 'zoom shrink smaller'),
    ('a-viewgrid', 'view-grid', 'A grid of icons', 'icon view tiles'),
    ('a-viewlist', 'view-list-details', 'A list with details', 'details view list'),
    ('a-sort', 'view-sort', 'A down arrow beside lines of different lengths', 'sort order arrange'),
    ('a-gear', 'gear', 'A cog', 'settings options'),
    ('a-pin', 'pin', 'A push pin', 'pinned keep attach'),
    ('a-eject', 'media-eject', 'An eject mark', 'eject remove disc'),
    ('a-add', 'list-add', 'A plus', 'add new plus'),
    ('a-remove', 'list-remove', 'A minus', 'remove minus'),
    ('a-terminal', 'terminal', 'A terminal prompt', 'console shell command line'),
    ('a-lock', 'lock', 'A padlock', 'lock secure private'),
    ('nbx', 'nebix', 'The Nebix mark, an ember spark in a blue orbit', 'nebix spark orbit ask'),

]

# The icons that are drawn in their own files: the size each is drawn for,
# and then as in `ICONS`.
OWN = [
    (16, 'chevron-down', 'A chevron pointing down', 'expand arrow'),
    (16, 'details-pane', 'A window with a pane at its bottom', 'details layout'),
    (16, 'developing', "A white wrench on blue, the mark of an app that runs from its developer's folder", 'developer wrench making folder sdk'),
    (16, 'insert-link', 'A page with a curved arrow', 'shortcut link'),
    (16, 'media-frame-next', 'A blue ball with a bar and a triangle after it, the next frame of what is held', 'video animation game step forward'),
    (16, 'media-frame-previous', 'A blue ball with a bar and a triangle before it, the frame before in what is held', 'video animation game step back'),
    (16, 'media-playback-pause', 'A blue ball with two bars, for holding what plays', 'hold stop wait video music game'),
    (16, 'media-playback-start', 'A blue ball with a triangle, for playing', 'play resume video music game'),
    (16, 'media-skip-backward', 'A blue ball with a bar and two triangles pointing at it, for the beginning', 'start again rewind first previous'),
    (16, 'sidebar-pane', 'A window with a pane on its left side', 'sidebar places layout'),
    (48, 'starred', 'A yellow star for what the person likes best', 'favorite star best'),
]

# The icons that point, which mirror in a right-to-left window.
MIRRORS = {
    'arrow-next',
    'arrow-previous',
    'command-arrow',
    'edit-redo',
    'edit-undo',
    'folder-copy',
    'go-next',
    'go-previous',
    'sidebar-pane',
}

SYMBOL = re.compile(r'<symbol id="([^"]+)" viewBox="([^"]+)">(.*?)</symbol>', re.S)
GRADIENT = re.compile(r'<(linearGradient|radialGradient) id="([^"]+)".*?</\1>', re.S)
TEXT = re.compile(r'<text([^>]*)>([^<]*)</text>')
USE = re.compile(r'<use href="#([^"]+)"\s*/>')
REFERENCE = re.compile(r'url\(#([^)]+)\)')


def read_symbols(spec):
    """The sprite's symbols, by ID, as (viewBox, content)."""
    symbols = {}
    for name, view_box, content in SYMBOL.findall(spec):
        assert name not in symbols, f"symbol {name} appears twice"
        symbols[name] = (view_box, content)
    return symbols


def read_gradients(spec):
    """Every gradient of the specification, by ID."""
    gradients = {}
    for match in GRADIENT.finditer(spec):
        name = match.group(2)
        assert gradients.get(name, match.group(0)) == match.group(0), f"{name} differs"
        gradients[name] = match.group(0)
    return gradients


def inline_uses(content, symbols):
    """The content with each `<use>` of another symbol replaced by that
    symbol's drawing in a group."""
    def replace(match):
        return "<g>" + inline_uses(symbols[match.group(1)][1], symbols) + "</g>"
    return USE.sub(replace, content)


def number(value):
    return f"{value:.2f}".rstrip("0").rstrip(".")


class Letters:
    """Outlines text with the two Noto Sans faces."""

    def __init__(self, directory):
        self.faces = {
            weight: TTFont(os.path.join(directory, f"NotoSans-{weight}.ttf"))
            for weight in ("Regular", "Bold")
        }

    def outline(self, attributes, text):
        """The `<path>` that draws `text` as its `<text>` attributes say."""
        found = dict(re.findall(r'([\w-]+)="([^"]*)"', attributes))
        weight = "Bold" if found.get("font-weight") == "700" else "Regular"
        font = self.faces[weight]
        scale = float(found["font-size"]) / font["head"].unitsPerEm
        names = [font.getBestCmap()[ord(letter)] for letter in text]
        width = sum(font["hmtx"][name][0] for name in names) * scale
        start = float(found["x"])
        if found.get("text-anchor") == "middle":
            start -= width / 2
        elif found.get("text-anchor") == "end":
            start -= width
        glyphs = font.getGlyphSet()
        pen = SVGPathPen(glyphs, ntos=number)
        pen_x = start
        for name in names:
            matrix = (scale, 0, 0, -scale, pen_x, float(found["y"]))
            glyphs[name].draw(TransformPen(pen, matrix))
            pen_x += font["hmtx"][name][0] * scale
        return f'<path d="{pen.getCommands()}" fill="{found["fill"]}"/>'


def write_icon(name, view_box, content, gradients, letters, directory):
    """Writes `name.svg` and returns the icon's size."""
    content = TEXT.sub(lambda m: letters.outline(m.group(1), m.group(2)), content)
    used = []
    for reference in REFERENCE.findall(content):
        if reference not in used:
            used.append(reference)
    defs = "".join(f"{gradients[reference]}\n" for reference in used)
    size = int(view_box.split()[2])
    assert view_box == f"0 0 {size} {size}", f"{name} is not square"
    color = f' color="{DEFAULT_COLOR}"' if "currentColor" in content else ""
    svg = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        + SPDX
        + f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view_box}" '
        + f'width="{size}" height="{size}"{color}>\n'
        + (f"<defs>\n{defs}</defs>\n" if defs else "")
        + content.strip()
        + "\n</svg>\n"
    )
    ElementTree.fromstring(svg)
    with open(os.path.join(directory, f"{name}.svg"), "w", encoding="utf-8") as file:
        file.write(svg)
    return size


def quoted(text):
    assert '"' not in text and "\\" not in text, text
    return f'"{text}"'


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    spec = open(sys.argv[1], encoding="utf-8").read()
    letters = Letters(sys.argv[2])
    symbols = read_symbols(spec)
    gradients = read_gradients(spec)
    assert set(symbols) == {row[0] for row in ICONS}, "the table and the sprite differ"
    names = [row[1] for row in ICONS + OWN]
    assert len(set(names)) == len(names), "two icons share a name"
    assert MIRRORS <= set(names), "a mirrored icon has no name"
    directory = os.path.join(os.path.dirname(os.path.abspath(__file__)), "icons")
    os.makedirs(directory, exist_ok=True)
    own = {f"{row[1]}.svg" for row in OWN}
    for old in set(os.listdir(directory)) - own:
        os.remove(os.path.join(directory, old))
    # REUSE-IgnoreStart: the header the index file gets, not this file's.
    index = [
        "# SPDX-FileCopyrightText: 2026 The Dukovo contributors\n"
        "# SPDX-License-Identifier: Apache-2.0 OR MIT\n\n"
        "# The system icon set (section 15.5 of the DukUI design): each icon's name,\n"
        "# what it shows, keywords to find it by, the size in pixels it is drawn for\n"
        "# and, where it points, `mirrors`. extract-icons.py writes this file.\n"
    ]
    # REUSE-IgnoreEnd
    for sprite, name, shows, keywords in sorted(ICONS + OWN, key=lambda row: row[1]):
        if isinstance(sprite, int):
            size = sprite
        else:
            view_box, content = symbols[sprite]
            content = inline_uses(content, symbols)
            size = write_icon(name, view_box, content, gradients, letters, directory)
        words = ", ".join(quoted(word) for word in keywords.split())
        entry = f'\n[[icon]]\nname = {quoted(name)}\nshows = {quoted(shows)}\n'
        entry += f"keywords = [{words}]\nsize = {size}\n"
        if name in MIRRORS:
            entry += "mirrors = true\n"
        index.append(entry)
    with open(os.path.join(directory, "index.toml"), "w", encoding="utf-8") as file:
        file.write("".join(index))
    print(f"{len(names)} icons in {directory}")


if __name__ == "__main__":
    main()
