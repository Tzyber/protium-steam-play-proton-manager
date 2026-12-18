import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import type { Cache, EnvironmentSnapshot, Http, HttpResponse } from "../../src/core/ports.js";
import { nodeFs } from "./fakeSteam";

export const SCAN_FIXTURE_GAME_COUNT = 500;
export const SCAN_FIXTURE_HEADER_COUNT = 250;
// die drei folgenden werte sind fixture-intern (manifest-kennung, http-latenz,
// startoptionen-raster); exportiert wurden sie von keinem aufrufer genutzt.
const SCAN_FIXTURE_FIRST_APP_ID = 10_000_000;
const SCAN_FIXTURE_HTTP_DELAY_MS = 5;
/** launch-options nur bei jedem zwanzigsten spiel (reale datei: 22 von 476). */
const SCAN_FIXTURE_LAUNCH_OPTION_EVERY = 20;

export type ScanPerformanceScenario = "cold" | "warm" | "offline";

interface ScanPerformanceFixture {
  root: string;
  environment: EnvironmentSnapshot;
  appIds: readonly number[];
  headerAppIds: readonly number[];
  launchOptionAppIds: readonly number[];
  localConfigText: string;
  cleanup: () => Promise<void>;
}

interface CountedHttp {
  http: Http;
  urls: string[];
}

interface MemoryCache {
  cache: Cache;
  values: Map<string, string>;
}

const manifest = (appId: number, index: number): string => `"AppState"
{
\t"appid"\t\t"${appId}"
\t"name"\t\t"Scan fixture game ${index + 1}"
\t"StateFlags"\t\t"4"
\t"SizeOnDisk"\t\t"${index + 1}000"
}
`;

const LIBRARY_FOLDERS = (root: string): string => `"libraryfolders"
{
\t"0"
\t{
\t\t"path"\t\t"${root}"
\t}
}
`;

const configVdf = (appIds: readonly number[]): string => {
  const mappings = [
    '\t\t\t\t\t"0"\n\t\t\t\t\t{\n\t\t\t\t\t\t"name"\t\t"proton_experimental"\n\t\t\t\t\t}',
    ...appIds.map(
      (appId) =>
        `\t\t\t\t\t"${appId}"\n\t\t\t\t\t{\n\t\t\t\t\t\t"name"\t\t"proton_experimental"\n\t\t\t\t\t}`,
    ),
  ].join("\n");
  return `"InstallConfigStore"
{
\t"Software"
\t{
\t\t"Valve"
\t\t{
\t\t\t"Steam"
\t\t\t{
\t\t\t\t"CompatToolMapping"
\t\t\t\t{
${mappings}
\t\t\t\t}
\t\t\t}
\t\t}
\t}
}
`;
};

// realistische localconfig: LastPlayed bei allen spielen, LaunchOptions nur bei
// jedem zwanzigsten (vorbild tests/fixtures/cross-parser-input.vdf:9-20).
const localConfigVdf = (appIds: readonly number[]): string => {
  const apps = appIds
    .map((appId, index) => {
      const launchOptions =
        index % SCAN_FIXTURE_LAUNCH_OPTION_EVERY === 0
          ? `\t\t\t\t\t\t"LaunchOptions"\t\t"MANGOHUD_CONFIG=\\"fps,cpu\\" PROTON_LOG_DIR=C:\\\\logs %command%"\n`
          : "";
      return (
        `\t\t\t\t\t"${appId}"\n` +
        `\t\t\t\t\t{\n` +
        launchOptions +
        `\t\t\t\t\t\t"LastPlayed"\t\t"1757000000"\n` +
        `\t\t\t\t\t}\n`
      );
    })
    .join("");
  return `"UserLocalConfigStore"
{
\t"Software"
\t{
\t\t"Valve"
\t\t{
\t\t\t"Steam"
\t\t\t{
\t\t\t\t"Apps"
\t\t\t\t{
${apps}\t\t\t\t}
\t\t\t}
\t\t}
\t}
}
`;
};

/** `gameCount` verkleinert das Fixture für die Kalibrierung des Bench-Gates:
 *  dieselbe Arbeit an weniger Spielen, damit die Messung die Maschine
 *  widerspiegelt, ohne den Durchlauf zu verlängern. */
export async function buildScanPerformanceFixture(options?: {
  gameCount?: number;
}): Promise<ScanPerformanceFixture> {
  const gameCount = options?.gameCount ?? SCAN_FIXTURE_GAME_COUNT;
  const tempRoot = await mkdtemp(join(tmpdir(), "protium-scan-"));
  const root = join(tempRoot, "Steam");
  const appsDir = join(root, "steamapps");
  const configDir = join(root, "config");
  const userConfigDir = join(root, "userdata", "1", "config");
  const cacheDir = join(root, "appcache", "librarycache");
  const appIds = Array.from({ length: gameCount }, (_, index) => SCAN_FIXTURE_FIRST_APP_ID + index);
  const headerAppIds = appIds.slice(0, SCAN_FIXTURE_HEADER_COUNT);
  const launchOptionAppIds = appIds.filter(
    (_, index) => index % SCAN_FIXTURE_LAUNCH_OPTION_EVERY === 0,
  );

  try {
    await Promise.all([
      mkdir(appsDir, { recursive: true }),
      mkdir(configDir, { recursive: true }),
      mkdir(userConfigDir, { recursive: true }),
    ]);
    await Promise.all([
      writeFile(join(appsDir, "libraryfolders.vdf"), LIBRARY_FOLDERS(root), "utf8"),
      writeFile(join(configDir, "config.vdf"), configVdf(appIds), "utf8"),
      writeFile(join(userConfigDir, "localconfig.vdf"), localConfigVdf(appIds), "utf8"),
    ]);

    await Promise.all(
      appIds.map((appId, index) =>
        writeFile(join(appsDir, `appmanifest_${appId}.acf`), manifest(appId, index), "utf8"),
      ),
    );
    await Promise.all(
      headerAppIds.map(async (appId, index) => {
        const hashDir = join(cacheDir, String(appId), `fixture-hash-${index + 1}`);
        await mkdir(hashDir, { recursive: true });
        await writeFile(join(hashDir, "library_header.jpg"), "fixture-cover", "utf8");
      }),
    );
  } catch (error) {
    await rm(tempRoot, { recursive: true, force: true });
    throw error;
  }

  return {
    root,
    environment: {
      generation: 1,
      steamRoot: root,
      libraries: [root],
      unavailableLibraries: [],
      systemCompatDirs: [],
      unavailableSystemCompatDirs: [],
    },
    appIds,
    headerAppIds,
    launchOptionAppIds,
    localConfigText: await readFile(join(userConfigDir, "localconfig.vdf"), "utf8"),
    cleanup: () => rm(tempRoot, { recursive: true, force: true }),
  };
}

export function createScanPerformanceHttp(scenario: ScanPerformanceScenario): CountedHttp {
  const urls: string[] = [];
  const response: HttpResponse = {
    status: 200,
    ok: true,
    text: JSON.stringify({ tier: "gold", confidence: "strong" }),
    headers: {},
  };
  return {
    urls,
    http: {
      async get(url: string) {
        urls.push(url);
        await delay(SCAN_FIXTURE_HTTP_DELAY_MS);
        if (scenario === "offline") throw new Error("fixture network offline");
        return response;
      },
    },
  };
}

export function createScanPerformanceCache(): MemoryCache {
  const values = new Map<string, string>();
  return {
    values,
    cache: {
      async get(key: string) {
        return values.get(key) ?? null;
      },
      async set(key: string, value: string) {
        values.set(key, value);
      },
    },
  };
}

export async function warmScanPerformanceCache(
  cache: Cache,
  appIds: readonly number[],
): Promise<void> {
  const fetchedAt = Date.now();
  await Promise.all(
    appIds.map((appId) =>
      cache.set(
        `protondb:${appId}`,
        JSON.stringify({ v: 2, tier: "gold", confidence: "strong", fetchedAt }),
      ),
    ),
  );
}

export { nodeFs };
