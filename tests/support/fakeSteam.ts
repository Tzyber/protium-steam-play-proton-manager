import {
  lstat,
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  realpath,
  rm,
  stat,
  symlink,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type {
  Cache,
  DirEntry,
  EnvironmentSnapshot,
  FileSystem,
  Http,
  HttpResponse,
  PathIdentity,
  System,
} from "../../src/core/ports.js";
import { MOCK_TOKEN_TTL_MS } from "./mockTokenTtl";

/** größenlimit, das der fake wie das rust-backend (16-MiB-caps) durchsetzt. */
export const MAX_FILE_BYTES = 16 * 1024 * 1024;

export function ensureSizeLimit(size: number): void {
  if (size > MAX_FILE_BYTES) {
    throw new Error(`datei zu groß (${size} bytes), übersprungen`);
  }
}

// ---- Fixture-Inhalte ----

const acf = (appId: number, name: string, flags: number, size: number) => `"AppState"
{
	"appid"		"${appId}"
	"name"		"${name}"
	"StateFlags"		"${flags}"
	"SizeOnDisk"		"${size}"
}
`;

const CONFIG_VDF = `"InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"CompatToolMapping"
				{
					"0"
					{
						"name"		"proton-cachyos-slr"
					}
					"620"
					{
						"name"		"GE-Proton9-27"
					}
					"730"
					{
						"name"		"proton-cachyos-slr"
					}
					"999999"
					{
						"name"		"proton-cachyos-slr"
					}
					"2207218128"
					{
						"name"		"proton-cachyos-slr"
					}
				}
			}
		}
	}
}
`;

// 620 hat startoptionen, die anderen spiele nichts (→ undefined im scan)
const LOCALCONFIG_VDF = `"UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"Apps"
				{
					"620"
					{
						"LaunchOptions"		"gamemoderun %command%"
					}
				}
			}
		}
	}
}
`;

// steamID64 76561198073717116 = accountID 113451388 (= userdata-ordner), MostRecent
const LOGINUSERS_VDF = `"users"
{
	"76561198073717116"
	{
		"AccountName"		"testaccount"
		"MostRecent"		"1"
	}
}
`;

const toolVdf = (internal: string, display: string) => `"compatibilitytools"
{
	"compat_tools"
	{
		"${internal}"
		{
			"install_path"		"."
			"display_name"		"${display}"
			"from_oslist"		"windows"
			"to_oslist"		"linux"
		}
	}
}
`;

// binary shortcuts.vdf fixture: ein shortcut mit appId 3641016077
// format: TYPE-KEY-VALUE
const SHORTCUT_VDF_BINARY = new Uint8Array([
  0x00,
  ...new TextEncoder().encode("shortcuts"),
  0x00,
  0x00, // type: MAP
  ...new TextEncoder().encode("0"),
  0x00, // entry key
  0x02, // type: int32
  ...new TextEncoder().encode("appid"),
  0x00,
  0x0d,
  0x7f,
  0x05,
  0xd9,
  0x01, // type: string
  ...new TextEncoder().encode("AppName"),
  0x00,
  ...new TextEncoder().encode("Test"),
  0x00,
  0x00, // type: MAP
  ...new TextEncoder().encode("tags"),
  0x00,
  0x01, // type: string
  ...new TextEncoder().encode("0"),
  0x00,
  ...new TextEncoder().encode("favorite"),
  0x00,
  0x08, // end tags
  0x08, // end entry
  0x08, // end root
]);

// trunkierte version: parse muss scheitern → "unreadable"
export const CORRUPT_SHORTCUT_VDF_BINARY = SHORTCUT_VDF_BINARY.slice(0, 10);

/**
 * baut einen fake-steam-baum, der dominiks reales setup abbildet:
 *  - root-library + externer mount (lib2)
 *  - lib2Dup: symlink auf lib2 → muss per identität dedupliziert werden
 *  - staleLib: pfad in libraryfolders.vdf, der nicht existiert (nicht gemountet)
 *  - root compatibilitytools.d: GE + "Proton-CachyOS Latest" (interner name == dir, ungenutzt)
 *  - systemCompat (analog /usr/share/steam/…): "proton-cachyos-slr" (genutzt von 730)
 *  spiele: 570 (root, default), 620 (lib2, GE), 730 (lib2, cachyos-slr),
 *          1493710 (proton exp → gefiltert), 9999 (korrupt → warning)
 */
export async function buildFakeSteam(): Promise<{
  home: string;
  root: string;
  lib2: string;
  lib2Dup: string;
  staleLib: string;
  systemCompat: string;
  userId: string;
  environment: EnvironmentSnapshot;
}> {
  const home = await mkdtemp(join(tmpdir(), "protium-"));
  const root = join(home, ".local/share/Steam");
  const lib2 = join(home, "mnt/games/SteamLibrary");
  const lib2Dup = join(home, "run/media/user/SteamLibrary"); // symlink → lib2
  const staleLib = join(home, "gone/SteamLibrary"); // nie angelegt
  const systemCompat = join(home, "usr/share/steam/compatibilitytools.d");

  await mkdir(join(root, "steamapps"), { recursive: true });
  await mkdir(join(root, "config"), { recursive: true });
  await mkdir(join(root, "compatibilitytools.d/GE-Proton9-27"), { recursive: true });
  await mkdir(join(root, "compatibilitytools.d/Proton-CachyOS Latest"), { recursive: true });
  await mkdir(join(lib2, "steamapps"), { recursive: true });
  await mkdir(join(home, "run/media/user"), { recursive: true });
  // lokaler bild-cache: appcache/librarycache/{appId}/{hash}/library_header.jpg
  const cacheHashDir = join(root, "appcache/librarycache/620/abc123hash");
  await mkdir(cacheHashDir, { recursive: true });
  await writeFile(join(cacheHashDir, "library_header.jpg"), "JPEGDATA");
  await symlink(lib2, lib2Dup, "dir");
  await mkdir(join(systemCompat, "proton-cachyos-slr"), { recursive: true });

  const libraryFolders = `"libraryfolders"
{
	"0" { "path" "${root}" }
	"1" { "path" "${lib2}" }
	"2" { "path" "${lib2Dup}" }
	"3" { "path" "${staleLib}" }
}`.replace(/\{ "path" "([^"]+)" \}/g, '\n\t{\n\t\t"path"\t\t"$1"\n\t}');
  await writeFile(join(root, "steamapps/libraryfolders.vdf"), libraryFolders);

  await writeFile(join(root, "steamapps/appmanifest_570.acf"), acf(570, "Dota 2", 6, 1610612736));
  await writeFile(
    join(root, "steamapps/appmanifest_1493710.acf"),
    acf(1493710, "Proton Experimental", 4, 500000000),
  );
  await writeFile(join(root, "steamapps/appmanifest_9999.acf"), '"AppState" { kaputt ohne close');
  await writeFile(join(root, "config/config.vdf"), CONFIG_VDF);
  await writeFile(
    join(root, "compatibilitytools.d/GE-Proton9-27/compatibilitytool.vdf"),
    toolVdf("GE-Proton9-27", "GE-Proton9-27"),
  );
  await writeFile(
    join(root, "compatibilitytools.d/Proton-CachyOS Latest/compatibilitytool.vdf"),
    toolVdf("Proton-CachyOS Latest", "Proton-CachyOS Latest"),
  );
  await writeFile(
    join(systemCompat, "proton-cachyos-slr/compatibilitytool.vdf"),
    toolVdf("proton-cachyos-slr", "proton-cachyos-11.0 (steam linux runtime)"),
  );

  await writeFile(join(lib2, "steamapps/appmanifest_620.acf"), acf(620, "Portal 2", 4, 12345678));
  await writeFile(
    join(lib2, "steamapps/appmanifest_730.acf"),
    acf(730, "Counter-Strike 2", 6, 98765432),
  );

  // Compatdata und Shadercache für Cleanup-Tests.
  await mkdir(join(root, "steamapps/compatdata/570"), { recursive: true });
  await mkdir(join(root, "steamapps/compatdata/999999"), { recursive: true });
  await mkdir(join(root, "steamapps/compatdata/3641016077"), { recursive: true });
  await mkdir(join(root, "steamapps/compatdata/foo"), { recursive: true });
  await mkdir(join(root, "steamapps/compatdata/0"), { recursive: true });
  await mkdir(join(root, "steamapps/shadercache/570"), { recursive: true });
  await mkdir(join(root, "steamapps/shadercache/888888"), { recursive: true });
  await symlink("/etc", join(root, "steamapps/compatdata/symlink_123"), "dir");
  await writeFile(
    join(root, "steamapps/compatdata/not_a_dir"),
    "sollte nicht als orphan gelistet werden",
  );

  const userId = "113451388";
  await mkdir(join(root, "userdata", userId, "config"), { recursive: true });
  await writeFile(join(root, "userdata", userId, "config", "localconfig.vdf"), LOCALCONFIG_VDF);
  await writeFile(join(root, "config", "loginusers.vdf"), LOGINUSERS_VDF);

  await writeFile(join(root, "userdata", userId, "config", "shortcuts.vdf"), SHORTCUT_VDF_BINARY);

  const environment: EnvironmentSnapshot = {
    generation: 1,
    steamRoot: root,
    libraries: [root, lib2],
    unavailableLibraries: [],
    systemCompatDirs: [systemCompat],
    unavailableSystemCompatDirs: [],
  };
  return { home, root, lib2, lib2Dup, staleLib, systemCompat, userId, environment };
}

// ---- port-adapter über node:fs (echtes dir-walking gegen fixtures) ----

export function nodeFs(): FileSystem {
  return {
    async exists(p) {
      try {
        await lstat(p);
        return true;
      } catch (error) {
        // Nur belegte Abwesenheit ist "existiert nicht": ENOENT/ENOTDIR sind
        // die beiden kanonischen Fälle, in denen der Pfad nachweislich fehlt.
        // EACCES, ELOOP, EIO oder EMFILE belegen nichts (INV-2) und werden
        // deshalb weitergereicht, statt still als "kein Pfad" zu gelten.
        const code = (error as { code?: unknown } | null)?.code;
        if (code === "ENOENT" || code === "ENOTDIR") return false;
        throw error;
      }
    },
    // Größenprüfung wie im Tauri-Adapter: stat, Limit, Read.
    async readTextFile(p) {
      const st = await stat(p).catch(() => null);
      if (st) ensureSizeLimit(st.size);
      return readFile(p, "utf8");
    },
    async readFile(p) {
      const st = await stat(p).catch(() => null);
      if (st) ensureSizeLimit(st.size);
      return readFile(p);
    },
    async readDir(p) {
      const entries = await readdir(p, { withFileTypes: true });
      return entries.map(
        (e): DirEntry => ({
          name: e.name,
          isDirectory: e.isDirectory(),
          isSymlink: e.isSymbolicLink(),
        }),
      );
    },
  };
}

/** system-port: pathIdentity via echtem stat; Environment wird vom Test
 *  explizit als Snapshot übergeben. */
export function fakeSystem(opts?: { environment?: EnvironmentSnapshot }): System {
  const environment =
    opts?.environment ??
    ({
      generation: 1,
      steamRoot: "/tmp/steam",
      libraries: ["/tmp/steam"],
      unavailableLibraries: [],
      systemCompatDirs: [],
      unavailableSystemCompatDirs: [],
    } satisfies EnvironmentSnapshot);
  return {
    async geTargetArch() {
      return "x86_64" as const;
    },
    async discoverSteamEnvironment() {
      return environment;
    },
    async listTrashEntries(library: string) {
      // fixture-fakes kennen keinen papierkorb; findTrashEntries wird separat getestet
      return { dir: `${library}/steamapps/.protium-trash`, present: false, entries: [] };
    },
    async restoreTrashEntry(library: string, entryName: string) {
      return {
        restoredPath: `${library}/steamapps/compatdata/${entryName.split("_")[1] ?? "0"}`,
        appId: Number(entryName.split("_")[1] ?? 0),
      };
    },
    async isSteamRunning() {
      return false;
    },
    async dirSize() {
      return { status: "measured" as const, sizeBytes: 4096 };
    },
    async batchDirSizes(paths) {
      return Object.fromEntries(
        paths.map((path) => [path, { status: "measured" as const, sizeBytes: 4096 }]),
      );
    },
    async pathIdentity(p): Promise<PathIdentity> {
      // wie der tauri-adapter: eine nicht erreichbare datei rejectet, kein null
      const rp = await realpath(p);
      const st = await stat(rp);
      return { realpath: rp, dev: String(st.dev), ino: String(st.ino) };
    },
    async installGeProton() {
      return "verified";
    },
    async cancelDownload() {},
    onDownloadProgress: async () => () => {},
    onInstallPhase: async () => () => {},
    async prepareDelete(request) {
      if (request.targetType !== "trash" && (await this.isSteamRunning())) {
        throw new Error("steam-running");
      }
      return {
        token: `token-${request.path}`,
        expiresAt: Date.now() + MOCK_TOKEN_TTL_MS,
        targetType: request.targetType,
        targetPath: request.path,
        consequences: [
          {
            path: request.path,
            action: request.targetType === "orphan" ? "trash" : "permanentDelete",
            description: `Delete ${request.targetType}`,
          },
        ],
      };
    },
    async executeDelete(token) {
      const path = token.replace(/^token-/, "");
      try {
        await rm(path, { recursive: true, force: true });
      } catch {}
      return { deletedPath: path };
    },
    async cancelDelete() {},
    async saveLaunchOptions() {
      throw new Error("write gate unavailable in test fixture");
    },
    async saveCompatTool() {
      throw new Error("write gate unavailable in test fixture");
    },
    async saveGlobalDefaultCompatTool() {
      throw new Error("write gate unavailable in test fixture");
    },
    async saveCompatToolsBulk() {
      throw new Error("write gate unavailable in test fixture");
    },
    async saveLaunchOptionsBulk() {
      throw new Error("write gate unavailable in test fixture");
    },
    // UI-bedienung: der fixture oeffnet nichts und liefert keine protokolle.
    async openExternal() {},
    async launchGame() {},
    async openPrefixFolder() {},
    async readPrefixVersions(entries) {
      return entries.map((entry) => ({
        appId: entry.appId,
        library: entry.library,
        state: "missing" as const,
      }));
    },
    async inspectOrphanSaves(entries) {
      return entries.map((entry) => ({
        appId: entry.appId,
        library: entry.library,
        state: "unknown" as const,
        fileCount: 0,
      }));
    },
    async listConfigBackups() {
      return [];
    },
    async readConfigBackupValues() {
      throw new Error("readConfigBackupValues: im Test nicht gefaked");
    },
    async openBackupsFolder() {},
    async logDiagnostic() {},
    async appVersion() {
      return "0.0.0-test";
    },
    async readLogTail() {
      return "";
    },
    async openLogsFolder() {},
  };
}

export function memCache(): Cache {
  const m = new Map<string, string>();
  return {
    async get(k) {
      return m.get(k) ?? null;
    },
    async set(k, v) {
      m.set(k, v);
    },
  };
}

/** http, das eine feste antwort pro url liefert; default 404 → tier unknown. */
export function fakeHttp(routes: Record<string, HttpResponse> = {}): Http {
  return {
    async get(url: string) {
      return routes[url] ?? { status: 404, ok: false, text: "", headers: {} };
    },
  };
}
