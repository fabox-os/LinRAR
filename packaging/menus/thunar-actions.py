#!/usr/bin/env python3
"""Add LinRAR to Thunar's right-click menu (XFCE), or take it out again.

    thunar-actions.py install [PROGRAM]
    thunar-actions.py remove

Thunar keeps its custom actions in one file per user, ~/.config/Thunar/uca.xml.
Only the entries whose id starts with "linrar-" are touched; the file as it was
before the first change is kept as uca.xml.before-linrar.
"""
import os
import shlex
import shutil
import sys
import xml.etree.ElementTree as ET

ARCHIVES = ";".join("*." + e for e in (
    "7z zip rar tar gz tgz bz2 tbz2 xz txz zst tzst lzma Z cab iso wim arj lzh lha cpio "
    "rpm deb jar apk squashfs 001").split())
ACTIONS = [
    ("add", "Add to archive…", "--add", False),
    ("add7z", "Add to .7z archive", "--add-7z", False),
    ("addzip", "Add to .zip archive", "--add-zip", False),
    ("extract", "Extract files…", "--extract", True),
    ("here", "Extract Here", "--extract-here", True),
    ("folder", "Extract to a new folder", "--extract-to-folder", True),
]

LABELS = {
    'pt': {'Add to archive…': 'Adicionar ao arquivo…', 'Add to "{}"': 'Adicionar a "{}"', 'Add to .7z archive': 'Adicionar a um arquivo .7z', 'Add to .zip archive': 'Adicionar a um arquivo .zip', 'Extract files…': 'Extrair ficheiros…', 'Extract Here': 'Extrair aqui', 'Extract to "{}/"': 'Extrair para "{}/"', 'Extract each to its own folder': 'Extrair cada um para sua pasta', 'Extract to a new folder': 'Extrair para uma nova pasta'},
    'es': {'Add to archive…': 'Añadir a un archivo comprimido…', 'Add to "{}"': 'Añadir a "{}"', 'Add to .7z archive': 'Añadir a un archivo .7z', 'Add to .zip archive': 'Añadir a un archivo .zip', 'Extract files…': 'Extraer archivos…', 'Extract Here': 'Extraer aquí', 'Extract to "{}/"': 'Extraer en "{}/"', 'Extract each to its own folder': 'Extraer cada uno en su carpeta', 'Extract to a new folder': 'Extraer en una carpeta nueva'},
    'fr': {'Add to archive…': 'Ajouter à une archive…', 'Add to "{}"': 'Ajouter à « {} »', 'Add to .7z archive': 'Ajouter à une archive .7z', 'Add to .zip archive': 'Ajouter à une archive .zip', 'Extract files…': 'Extraire les fichiers…', 'Extract Here': 'Extraire ici', 'Extract to "{}/"': 'Extraire vers « {}/ »', 'Extract each to its own folder': 'Extraire chacun dans son dossier', 'Extract to a new folder': 'Extraire dans un nouveau dossier'},
    'zh': {'Add to archive…': '添加到压缩包…', 'Add to "{}"': '添加到 "{}"', 'Add to .7z archive': '添加到 .7z 压缩包', 'Add to .zip archive': '添加到 .zip 压缩包', 'Extract files…': '解压文件…', 'Extract Here': '解压到当前位置', 'Extract to "{}/"': '解压到 "{}/"', 'Extract each to its own folder': '分别解压到各自的文件夹', 'Extract to a new folder': '解压到新文件夹'},
    'ja': {'Add to archive…': 'アーカイブに追加…', 'Add to "{}"': '「{}」に追加', 'Add to .7z archive': '.7z に圧縮', 'Add to .zip archive': '.zip に圧縮', 'Extract files…': 'ファイルを展開…', 'Extract Here': 'ここに展開', 'Extract to "{}/"': '「{}/」に展開', 'Extract each to its own folder': 'それぞれ別のフォルダーに展開', 'Extract to a new folder': '新しいフォルダーに展開'},
    'ko': {'Add to archive…': '압축 파일에 추가…', 'Add to "{}"': '"{}"에 추가', 'Add to .7z archive': '.7z로 압축', 'Add to .zip archive': '.zip으로 압축', 'Extract files…': '파일 압축 풀기…', 'Extract Here': '여기에 풀기', 'Extract to "{}/"': '"{}/"에 풀기', 'Extract each to its own folder': '각각 별도 폴더에 풀기', 'Extract to a new folder': '새 폴더에 풀기'},
    'nl': {'Add to archive…': 'Aan archief toevoegen…', 'Add to "{}"': 'Toevoegen aan "{}"', 'Add to .7z archive': 'Aan .7z-archief toevoegen', 'Add to .zip archive': 'Aan .zip-archief toevoegen', 'Extract files…': 'Bestanden uitpakken…', 'Extract Here': 'Hier uitpakken', 'Extract to "{}/"': 'Uitpakken naar "{}/"', 'Extract each to its own folder': 'Elk in een eigen map uitpakken', 'Extract to a new folder': 'Uitpakken naar een nieuwe map'},
    'nb': {'Add to archive…': 'Legg til i arkiv…', 'Add to "{}"': 'Legg til i «{}»', 'Add to .7z archive': 'Legg til i .7z-arkiv', 'Add to .zip archive': 'Legg til i .zip-arkiv', 'Extract files…': 'Pakk ut filer…', 'Extract Here': 'Pakk ut her', 'Extract to "{}/"': 'Pakk ut til «{}/»', 'Extract each to its own folder': 'Pakk ut hver til sin mappe', 'Extract to a new folder': 'Pakk ut til ny mappe'},
    'ru': {'Add to archive…': 'Добавить в архив…', 'Add to "{}"': 'Добавить в «{}»', 'Add to .7z archive': 'Добавить в архив .7z', 'Add to .zip archive': 'Добавить в архив .zip', 'Extract files…': 'Извлечь файлы…', 'Extract Here': 'Извлечь сюда', 'Extract to "{}/"': 'Извлечь в «{}/»', 'Extract each to its own folder': 'Извлечь каждый в свою папку', 'Extract to a new folder': 'Извлечь в новую папку'},
}


def language():
    """The one chosen in LinRAR's Settings, else the desktop's."""
    config = os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config")
    wishes = []
    try:
        with open(os.path.join(config, "linrar", "language"), encoding="utf-8") as f:
            wishes.append(f.read().strip())
    except OSError:
        pass
    locale = next((os.environ[k] for k in ("LC_ALL", "LC_MESSAGES", "LANG") if os.environ.get(k)), "")
    if locale not in ("C", "POSIX"):
        wishes += os.environ.get("LANGUAGE", "").split(":")
    wishes.append(locale)
    for wish in wishes:
        code = wish.replace("-", "_").split("_")[0].split(".")[0].split("@")[0].lower()
        code = "nb" if code in ("no", "nn") else code
        if code == "en" or code in LABELS:
            return code
    return "en"


def tr(english):
    return LABELS.get(language(), {}).get(english, english)


def main(argv):
    if not argv or argv[0] not in ("install", "remove"):
        sys.exit(__doc__)
    config = os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config")
    path = os.path.join(config, "Thunar", "uca.xml")
    if not os.path.exists(path):
        if argv[0] == "remove":
            return
        os.makedirs(os.path.dirname(path), exist_ok=True)
        # a user file replaces the system one, so start from that to keep its actions
        system = "/etc/xdg/Thunar/uca.xml"
        if os.path.exists(system):
            shutil.copyfile(system, path)
        else:
            with open(path, "w", encoding="utf-8") as f:
                f.write("<actions/>")
    tree = ET.parse(path)  # a file that cannot be read is left alone
    root = tree.getroot()
    backup = path + ".before-linrar"
    if not os.path.exists(backup):
        shutil.copyfile(path, backup)
    for action in list(root):
        if (action.findtext("unique-id") or "").startswith("linrar-"):
            root.remove(action)
    if argv[0] == "install":
        program = shlex.quote(argv[1] if len(argv) > 1 else "linrar")
        for key, name, flag, archives_only in ACTIONS:
            action = ET.SubElement(root, "action")
            fields = [("icon", "linrar"), ("name", tr(name)), ("submenu", "LinRAR"), ("unique-id", "linrar-" + key),
                      ("command", f"{program} {flag} -- %F"), ("description", tr(name)),
                      ("patterns", ARCHIVES if archives_only else "*")]
            for tag, text in fields:
                ET.SubElement(action, tag).text = text
            kinds = ["audio-files", "image-files", "other-files", "text-files", "video-files"]
            if not archives_only:
                kinds.append("directories")
            for kind in kinds:
                ET.SubElement(action, kind)
    ET.indent(tree)
    tree.write(path + ".new", encoding="UTF-8", xml_declaration=True)
    os.replace(path + ".new", path)


if __name__ == "__main__":
    main(sys.argv[1:])
