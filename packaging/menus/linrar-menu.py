# LinRAR's entries in the right-click menu of GNOME Files (Nautilus), Nemo (Cinnamon)
# and Caja (MATE), which share one extension interface. Each needs its Python binding
# (nautilus-python, nemo-python or python-caja) and a restart of the file manager.
import importlib
import os
import shutil
import subprocess

from gi.repository import GObject

# the installer writes the file manager and the full path of the program here
FILE_MANAGER = "Nautilus"
LINRAR = "linrar"
Nautilus = importlib.import_module("gi.repository." + FILE_MANAGER)  # or Nemo, or Caja

ARCHIVES = (
    ".7z", ".zip", ".rar", ".tar", ".gz", ".tgz", ".bz2", ".tbz2", ".xz", ".txz", ".zst", ".tzst",
    ".lzma", ".z", ".cab", ".iso", ".wim", ".arj", ".lzh", ".lha", ".cpio", ".rpm", ".deb",
    ".jar", ".apk", ".squashfs", ".001",
)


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


def stem(name):
    """The name without its archive extensions."""
    base = os.path.splitext(name)[0]
    if base.lower().endswith(".tar"):
        base = base[:-4]
    return base or name


def new_name(paths, is_dir):
    """What LinRAR will call a new archive of these files (before any " (2)")."""
    if len(paths) > 1:
        return os.path.basename(os.path.dirname(paths[0])) or "archive"
    name = os.path.basename(paths[0])
    return name if is_dir else os.path.splitext(name)[0]


def label(text):
    # menus read a single underscore as "underline the next letter"
    return text.replace("_", "__")


def run(_item, flag, paths):
    program = shutil.which(LINRAR) or LINRAR
    subprocess.Popen([program, flag, "--", *paths], start_new_session=True)


class LinRarMenu(GObject.GObject, Nautilus.MenuProvider):
    def get_file_items(self, *args):
        files = args[-1]  # older versions pass the window first
        paths = [f.get_location().get_path() for f in files]
        if not paths or not all(paths):
            return []  # something that is not a local file

        entries = []

        def entry(key, text, flag):
            entries.append((key, text, flag))

        name = new_name(paths, files[0].is_directory())
        entry("add", tr("Add to archive…"), "--add")
        entry("7z", tr('Add to "{}"').format(f"{name}.7z"), "--add-7z")
        entry("zip", tr('Add to "{}"').format(f"{name}.zip"), "--add-zip")

        if all(not f.is_directory() and f.get_name().lower().endswith(ARCHIVES) for f in files):
            one = len(files) == 1
            if one:
                entry("extract", tr("Extract files…"), "--extract")
            entry("here", tr("Extract Here"), "--extract-here")
            folder = tr('Extract to "{}/"').format(stem(files[0].get_name())) if one else tr("Extract each to its own folder")
            entry("folder", folder, "--extract-to-folder")

        menu = Nautilus.Menu()
        for key, text, flag in entries:
            item = Nautilus.MenuItem(name=f"LinRAR::{key}", label=label(text))
            item.connect("activate", run, flag, paths)
            menu.append_item(item)
        top = Nautilus.MenuItem(name="LinRAR::menu", label="LinRAR")
        top.set_submenu(menu)
        return [top]
