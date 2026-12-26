// Fetch the llama.cpp server Chief bundles.
//
// The engine is part of the installation rather than something the user has to
// install, so `llama-server` and the shared libraries it loads have to be on
// disk before Tauri builds a bundle. This script puts them in
// `src-tauri/binaries/`, where `externalBin` and `resources` pick them up.
//
// It is idempotent: a second run with the same pinned build does nothing.
//
// The default is the GPU build for each platform, and every one of them still
// runs on a machine with no GPU at all. Apple silicon's build has Metal
// compiled in and Intel's has none to offer. Windows and Linux get upstream's
// Vulkan build, which is the CPU build plus one dynamically loaded backend: a
// machine without a Vulkan driver fails to load that one library, silently, and
// runs on the CPU exactly as it did before. Vulkan rather than CUDA because it
// reaches NVIDIA, AMD and Intel alike for about fifty megabytes; CUDA reaches
// NVIDIA only and brings several hundred megabytes of runtime with it, so it
// is available here for a local build and not shipped.
//
// `CHIEF_ENGINE_BACKEND` chooses: `gpu` (the default), `cpu` for the build
// Chief shipped before, or `cuda` for Windows x64.

import { createReadStream, createWriteStream } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { Readable } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

/**
 * The llama.cpp build Chief ships. Bump deliberately, not automatically, and
 * replace `FINGERPRINTS` below with it.
 */
const BUILD = 'b11454';

const RELEASE = `https://github.com/ggml-org/llama.cpp/releases/download/${BUILD}`;

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const BINARIES = path.join(ROOT, 'src-tauri', 'binaries');
const LIBRARIES = path.join(BINARIES, 'lib');
/** Records which build is already unpacked, so a rerun can do nothing. */
const STAMP = path.join(BINARIES, '.build');

/** The backends this script can fetch, and the one it fetches unasked. */
export const BACKENDS = ['gpu', 'cpu', 'cuda'];
export const DEFAULT_BACKEND = 'gpu';

/**
 * The CUDA runtime a `cuda` engine is built against. 12.x rather than 13.x
 * because 13 dropped the Maxwell, Pascal and Volta cards 12 still runs on, and
 * a local CUDA build is most likely wanted on exactly the older machine whose
 * GPU is worth using and whose Vulkan driver is not.
 */
const CUDA = '12.4';

/**
 * What each backend fetches for each platform, as the archives to unpack into
 * one directory. `null` means upstream publishes no such build.
 *
 * Where a platform has no GPU build worth shipping, `gpu` takes the CPU one
 * rather than failing: Intel Macs have no Metal build upstream, and Windows on
 * Arm's only GPU build targets one family of Qualcomm GPU through OpenCL. The
 * default has to produce an engine everywhere Chief builds.
 */
const ASSETS = {
  cpu: {
    'linux-x64': ['ubuntu-x64.tar.gz'],
    'linux-arm64': ['ubuntu-arm64.tar.gz'],
    'darwin-x64': ['macos-x64.tar.gz'],
    'darwin-arm64': ['macos-arm64.tar.gz'],
    'win32-x64': ['win-cpu-x64.zip'],
    'win32-arm64': ['win-cpu-arm64.zip'],
  },
  gpu: {
    'linux-x64': ['ubuntu-vulkan-x64.tar.gz'],
    'linux-arm64': ['ubuntu-vulkan-arm64.tar.gz'],
    'darwin-x64': ['macos-x64.tar.gz'],
    // The same archive as `cpu`: upstream builds Apple silicon with Metal on,
    // and the shader library embedded in the binary.
    'darwin-arm64': ['macos-arm64.tar.gz'],
    'win32-x64': ['win-vulkan-x64.zip'],
    'win32-arm64': ['win-cpu-arm64.zip'],
  },
  cuda: {
    'linux-x64': null,
    'linux-arm64': null,
    'darwin-x64': null,
    'darwin-arm64': null,
    // The runtime is a second archive, named without the build: upstream
    // publishes it once per CUDA version rather than once per release.
    'win32-x64': [`win-cuda-${CUDA}-x64.zip`, `!cudart-llama-bin-win-cuda-${CUDA}-x64.zip`],
    'win32-arm64': null,
  },
};

/**
 * The file names to download for a platform and backend.
 *
 * Pure, so the choice that decides what every installer carries is tested
 * rather than read. A name marked `!` is used as it stands; every other one is
 * prefixed with the pinned build, which is how upstream names them.
 */
export function assetsFor(platform, backend = DEFAULT_BACKEND, build = BUILD) {
  if (!BACKENDS.includes(backend)) {
    throw new Error(
      `CHIEF_ENGINE_BACKEND must be one of ${BACKENDS.join(', ')}, not \`${backend}\`.`,
    );
  }

  const assets = ASSETS[backend][platform];

  if (assets === undefined) {
    throw new Error(`Chief has no llama.cpp build for ${platform}.`);
  }

  if (assets === null) {
    const offered = Object.keys(ASSETS[backend]).filter((key) => ASSETS[backend][key] !== null);
    throw new Error(
      `llama.cpp publishes no ${backend} build for ${platform}; it has one for ${offered.join(', ')}. ` +
        `The default, ${DEFAULT_BACKEND}, uses the GPU through Vulkan or Metal where there is one.`,
    );
  }

  return assets.map((asset) =>
    asset.startsWith('!') ? asset.slice(1) : `llama-${build}-bin-${asset}`,
  );
}

/**
 * The SHA-256 of every archive above, for `BUILD`.
 *
 * What is unpacked here is run on the machine of everybody who installs Chief,
 * and a release's files can be replaced after it is published. An archive that
 * is not listed, or does not match, stops the build.
 */
export const FINGERPRINTS = {
  'cudart-llama-bin-win-cuda-12.4-x64.zip':
    '8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6',
  'llama-b11454-bin-macos-arm64.tar.gz':
    'c43f465f442752ebb55adda996653798ac23f62fcc7f8c5e6452d57d40ff34b0',
  'llama-b11454-bin-macos-x64.tar.gz':
    'c5cd5f7ec3236fffc9cab3f3ad46a088fbe99245d70bc43014673e3113e6a102',
  'llama-b11454-bin-ubuntu-arm64.tar.gz':
    'f14023248e8fe3ca2bd9427419b8091d821eeb71561678f53b9b0b84b6b49966',
  'llama-b11454-bin-ubuntu-vulkan-arm64.tar.gz':
    '0c22aa45957c47ed11fc39cd11c19dba6e4929eb563af0500dda42ca32bc65fe',
  'llama-b11454-bin-ubuntu-vulkan-x64.tar.gz':
    'c1618a98d00008e61548edef106ca9f5f7e26381e7cd85b25fdef36bbb82477a',
  'llama-b11454-bin-ubuntu-x64.tar.gz':
    '02c892db355f05876e4fea2d0131881c987df3349dbcea35a30d1256822d3987',
  'llama-b11454-bin-win-cpu-arm64.zip':
    '8b71462cabcdc7deeca023f900373a9881dfce0107c0c93e8069326b780e2951',
  'llama-b11454-bin-win-cpu-x64.zip':
    '41e4910dbf94d1d67bc951e3a04f5761be1953eb79c001e4aabe4ac1bccbdf6c',
  'llama-b11454-bin-win-cuda-12.4-x64.zip':
    '0451883f9ab809ce20f5ec2814c49d57abb920a0d015836a655a129fca9d430c',
  'llama-b11454-bin-win-vulkan-x64.zip':
    '1188dcca7347213db4f25f75817c9c32b25c0aa83ad81ac133e82c479f952dc7',
};

/** Stop unless `archive` is the file `name` was when its fingerprint was taken. */
export async function verify(archive, name) {
  const expected = FINGERPRINTS[name];

  if (expected === undefined) {
    throw new Error(`${name} has no fingerprint in FINGERPRINTS, so it cannot be checked.`);
  }

  const hash = createHash('sha256');
  await pipeline(createReadStream(archive), hash);
  const found = hash.digest('hex');

  if (found !== expected) {
    throw new Error(
      `${name} is not the file Chief expects, so it was not unpacked. ` +
        `Expected SHA-256 ${expected}, found ${found}.`,
    );
  }
}

/**
 * The Rust triples we can fetch an engine for, and the asset key each one
 * wants.
 *
 * A build that cross-compiles asks for a triple that is not this machine's:
 * macOS builds both Apple architectures on one arm64 runner, and the Intel
 * half needs the Intel server beside it. Without this the sidecar is named
 * after the host and Tauri stops with `resource path
 * binaries/llama-server-x86_64-apple-darwin doesn't exist` — which is exactly
 * how the first release of this app failed.
 */
const TRIPLES = {
  'x86_64-apple-darwin': 'darwin-x64',
  'aarch64-apple-darwin': 'darwin-arm64',
  'x86_64-unknown-linux-gnu': 'linux-x64',
  'aarch64-unknown-linux-gnu': 'linux-arm64',
  'x86_64-pc-windows-msvc': 'win32-x64',
  'aarch64-pc-windows-msvc': 'win32-arm64',
};

/** What counts as a shared library the server needs beside it. */
const LIBRARY_PATTERN = /(\.so(\.\d+)*|\.dylib|\.dll|\.metal)$/i;

/**
 * macOS 12's Accelerate framework lacks the ILP64 symbol in the prebuilt.
 *
 * Only ever true for the machine doing the building: the fallback compiles
 * llama.cpp here, so it cannot produce a server for a platform this is not.
 */
function needsMacos12Fallback(target, host) {
  if (target !== host) return false;
  if (process.platform !== 'darwin' || process.arch !== 'x64') return false;

  const version = execFileSync('sw_vers', ['-productVersion'], { encoding: 'utf8' });
  return Number.parseInt(version.trim(), 10) < 13;
}

/**
 * The Rust host triple, which is the suffix Tauri expects on a sidecar. Asking
 * rustc is the only way to be right about it on every machine.
 */
function hostTriple() {
  const report = execFileSync('rustc', ['-vV'], { encoding: 'utf8' });
  const host = /^host:\s*(\S+)$/m.exec(report);

  if (host === null) throw new Error('could not read the host triple from `rustc -vV`');

  return host[1];
}

async function exists(target) {
  try {
    await fs.access(target);
    return true;
  } catch {
    return false;
  }
}

/** Has this exact build already been unpacked? */
async function alreadyHere(sidecar, stamp) {
  if (!(await exists(sidecar))) return false;

  const stamped = await fs.readFile(STAMP, 'utf8').catch(() => '');

  return stamped.trim() === stamp;
}

async function download(url, destination) {
  const response = await fetch(url, { redirect: 'follow' });

  if (!response.ok || response.body === null) {
    throw new Error(`could not download ${url}: HTTP ${response.status}`);
  }

  await pipeline(Readable.fromWeb(response.body), createWriteStream(destination));
}

/**
 * Build a macOS 12-compatible server without the unavailable Accelerate BLAS
 * backend.
 *
 * The source has no fingerprint: GitHub makes that archive on request and does
 * not promise the same bytes twice. It is only ever built for this machine.
 */
async function buildMacos12Server(scratch) {
  const sourceArchive = path.join(scratch, `${BUILD}.tar.gz`);
  await download(
    `https://github.com/ggml-org/llama.cpp/archive/refs/tags/${BUILD}.tar.gz`,
    sourceArchive,
  );

  const source = path.join(scratch, 'source');
  await fs.mkdir(source, { recursive: true });
  unpack(sourceArchive, source);

  const sourceRoot = (await fs.readdir(source, { withFileTypes: true })).find((entry) =>
    entry.isDirectory(),
  );
  if (sourceRoot === undefined) throw new Error(`${BUILD} source archive is empty`);

  const build = path.join(scratch, 'build');
  execFileSync(
    'cmake',
    [
      '-S',
      path.join(source, sourceRoot.name),
      '-B',
      build,
      '-DCMAKE_BUILD_TYPE=Release',
      '-DGGML_BLAS=OFF',
      '-DGGML_METAL=OFF',
      '-DLLAMA_BUILD_UI=OFF',
      '-DLLAMA_USE_PREBUILT_UI=OFF',
      '-DLLAMA_BUILD_SERVER=ON',
      '-DLLAMA_BUILD_TESTS=OFF',
      '-DLLAMA_BUILD_EXAMPLES=OFF',
    ],
    { stdio: 'inherit' },
  );
  execFileSync('cmake', ['--build', build, '--target', 'llama-server', '--parallel', '1'], {
    stdio: 'inherit',
  });

  return path.join(build, 'bin');
}

/**
 * Unpack an archive. `tar` reads both gzipped tarballs and zips: the zip case
 * is Windows only, where `tar.exe` is bsdtar and handles them.
 */
function unpack(archive, into) {
  execFileSync('tar', ['-xf', archive, '-C', into], { stdio: 'inherit' });
}

/**
 * Every file in `directory`, however deeply nested the archive turns out to be.
 *
 * Symlinks count. The release ships each library under its real name and its
 * SONAME — `libllama.so.0` pointing at `libllama.so.0.1.2` — and the SONAME is
 * the one `llama-server` asks the loader for, so dropping the links would leave
 * the server unable to start.
 */
async function walk(directory) {
  const entries = await fs.readdir(directory, { withFileTypes: true });
  const found = [];

  for (const entry of entries) {
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) found.push(...(await walk(full)));
    else if (entry.isFile() || entry.isSymbolicLink()) found.push(full);
  }

  return found;
}

async function main() {
  const host = hostTriple();
  // `CHIEF_ENGINE_TARGET` is how a cross-compiling build asks for the engine
  // that matches what it is about to link, rather than the one that matches
  // the runner it is standing on.
  const target = process.env.CHIEF_ENGINE_TARGET?.trim() || host;
  const platform = TRIPLES[target];

  if (platform === undefined) {
    throw new Error(
      `Chief has no llama.cpp build for ${target}. It bundles: ${Object.keys(TRIPLES).join(', ')}.`,
    );
  }

  const backend = process.env.CHIEF_ENGINE_BACKEND?.trim() || DEFAULT_BACKEND;
  const assets = assetsFor(platform, backend);

  const serverName = target.includes('windows') ? 'llama-server.exe' : 'llama-server';
  const fallback = needsMacos12Fallback(target, host);
  // The backend is part of the stamp, so switching it fetches again rather
  // than finding the other build already here and keeping it.
  const stamp = fallback ? `${BUILD}-macos12-no-blas-${target}` : `${BUILD}-${backend}-${target}`;

  const sidecar = path.join(BINARIES, `llama-server-${target}${path.extname(serverName)}`);

  if (await alreadyHere(sidecar, stamp)) {
    console.log(`llama.cpp ${BUILD} (${backend}) is already here.`);
    return;
  }

  const scratch = await fs.mkdtemp(path.join(os.tmpdir(), 'chief-llama-'));

  try {
    let files;
    if (fallback) {
      console.log(`Building llama.cpp ${BUILD} without BLAS for macOS 12 or older…`);
      files = await walk(await buildMacos12Server(scratch));
    } else {
      console.log(`Fetching llama.cpp ${BUILD} (${backend}) for ${platform}…`);

      // Every archive lands in one directory, because a CUDA engine is two of
      // them and the server needs the runtime's libraries beside its own.
      const unpacked = path.join(scratch, 'unpacked');
      await fs.mkdir(unpacked, { recursive: true });

      for (const asset of assets) {
        const archive = path.join(scratch, asset);
        await download(`${RELEASE}/${asset}`, archive);
        await verify(archive, asset);
        unpack(archive, unpacked);
      }

      files = await walk(unpacked);
    }
    const server = files.find((file) => path.basename(file) === serverName);

    if (server === undefined) {
      throw new Error(`${assets.join(' + ')} does not contain ${serverName}`);
    }

    // Start clean: a stale library from an older build would be found first and
    // fail to load against the new server.
    await fs.rm(LIBRARIES, { recursive: true, force: true });
    await fs.mkdir(LIBRARIES, { recursive: true });

    await fs.copyFile(server, sidecar);
    await fs.chmod(sidecar, 0o755);

    // Copied rather than linked: `copyFile` follows the symlink, so every name
    // the loader might ask for is a real file. Bundling never has to reason
    // about links, at the cost of a few megabytes beside a model of two
    // gigabytes.
    let libraries = 0;
    for (const file of files.filter((file) => LIBRARY_PATTERN.test(file))) {
      await fs.copyFile(file, path.join(LIBRARIES, path.basename(file)));
      libraries += 1;
    }

    await fs.writeFile(STAMP, `${stamp}\n`);

    console.log(
      `Installed ${path.relative(ROOT, sidecar)} and ${libraries} libraries into ${path.relative(ROOT, LIBRARIES)}.`,
    );
  } finally {
    await fs.rm(scratch, { recursive: true, force: true });
  }
}

// Imported by the tests for `assetsFor`, which must not start a download.
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  main().catch((cause) => {
    console.error(`\nCould not fetch the llama.cpp server: ${cause.message}`);
    process.exit(1);
  });
}
