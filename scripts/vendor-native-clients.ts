// Packs the crates.io sources that the toolchain's native clients need,
// so that native programs build offline. Run it after changing the crate's
// dependencies: bun scripts/vendor-native-clients.ts
import { mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { gzipSync } from "node:zlib"

const root = resolve(import.meta.dir, "..")
const crate = join(root, "crates/seseragi-native-clients")
const output = join(crate, "vendor.tar.gz")
const lockOutput = join(crate, "vendor.lock")
const licenseOutput = join(crate, "THIRD-PARTY-LICENSES")

/** The license of every crate, with each distinct text once. */
const licenses = async (vendor: string) => {
  const crates: string[] = []
  const texts = new Map<string, string[]>()
  for (const name of (await readdir(vendor)).sort()) {
    const directory = join(vendor, name)
    const manifest = await readFile(join(directory, "Cargo.toml"), "utf8")
    const expression = manifest.match(/^license = "([^"]+)"/m)?.[1]
    if (!expression) throw new Error(`${name} has no license`)
    crates.push(`- ${name}: ${expression}`)
    const files = (await readdir(directory)).filter((file) =>
      /^(licen[sc]e|copying|notice)/i.test(file)
    )
    // Every crate without a text of its own is available under Apache-2.0,
    // whose text other crates carry.
    if (files.length === 0 && !expression.includes("Apache-2.0")) {
      throw new Error(`${name} has no license text`)
    }
    for (const file of files.sort()) {
      const text = (await readFile(join(directory, file), "utf8"))
        .replaceAll("\r\n", "\n")
        .trim()
      texts.set(text, [...(texts.get(text) ?? []), `${name}/${file}`])
    }
  }
  const sections = [...texts].map(
    ([text, files]) => `${"=".repeat(72)}\n${files.join("\n")}\n\n${text}\n`
  )
  return `The seseragi command carries these crates and links them into native programs
that use HttpClient or WebSocketClient. A crate without a text of its own is used under
Apache-2.0, whose text is below.

${crates.join("\n")}

${sections.join("\n")}`
}

const run = async (command: string[], cwd: string) => {
  const child = Bun.spawn(command, { cwd, stdout: "ignore", stderr: "inherit" })
  if ((await child.exited) !== 0) throw new Error(`${command.join(" ")} failed`)
}

/** A ustar header for a regular file, with no owner or time. */
const header = (path: string, size: number) => {
  let name = path
  let prefix = ""
  if (Buffer.byteLength(path) > 100) {
    const cut = path.indexOf("/", path.length - 101)
    prefix = path.slice(0, cut)
    name = path.slice(cut + 1)
    if (cut < 0 || prefix.length > 155) throw new Error(`long path ${path}`)
  }
  const block = Buffer.alloc(512)
  block.write(name, 0)
  block.write("0000644\0", 100)
  block.write("0000000\0", 108)
  block.write("0000000\0", 116)
  block.write(`${size.toString(8).padStart(11, "0")}\0`, 124)
  block.write("00000000000\0", 136)
  block.write("        ", 148)
  block.write("0", 156)
  block.write("ustar\0", 257)
  block.write("00", 263)
  block.write(prefix, 345)
  const sum = block.reduce((total, byte) => total + byte, 0)
  block.write(`${sum.toString(8).padStart(6, "0")}\0 `, 148)
  return block
}

const directory = await mkdtemp(join(tmpdir(), "seseragi-vendor-"))
try {
  const manifest = await readFile(join(crate, "Cargo.toml"), "utf8")
  const patch = await readFile(join(crate, "bundle.toml"), "utf8")
  await run(["cp", "-R", join(crate, "src"), join(directory, "src")], root)
  await run(["cp", "-R", join(crate, "ring"), join(directory, "ring")], root)
  await run(
    [
      "cp",
      "-R",
      join(root, "crates/seseragi-provider-abi/src"),
      join(directory, "abi-src"),
    ],
    root
  )
  await run(["mkdir", "provider-abi"], directory)
  await run(["mv", "abi-src", "provider-abi/src"], directory)
  const abi = await readFile(
    join(root, "crates/seseragi-provider-abi/Cargo.toml"),
    "utf8"
  )
  const version = abi.match(/^version = "([^"]+)"/m)?.[1]
  await writeFile(
    join(directory, "provider-abi/Cargo.toml"),
    `[package]\nname = "seseragi-provider-abi"\nversion = "${version}"\nedition = "2021"\n`
  )
  await writeFile(join(directory, "Cargo.toml"), `${manifest}\n${patch}`)
  // An existing lock keeps the versions; delete it to update them.
  const lock = Bun.file(lockOutput)
  if (await lock.exists()) {
    await writeFile(join(directory, "Cargo.lock"), await lock.text())
  }
  await run(["cargo", "vendor", "--versioned-dirs", "vendor"], directory)
  const vendor = join(directory, "vendor")
  const files = (
    await readdir(vendor, { recursive: true, withFileTypes: true })
  )
    .filter((entry) => entry.isFile())
    .map((entry) =>
      join(entry.parentPath, entry.name)
        .slice(vendor.length + 1)
        .replaceAll("\\", "/")
    )
    .sort()
  const blocks: Buffer[] = []
  for (const file of files) {
    const content = await readFile(join(vendor, file))
    blocks.push(header(file, content.length), content)
    blocks.push(Buffer.alloc((512 - (content.length % 512)) % 512))
  }
  blocks.push(Buffer.alloc(1024))
  await writeFile(output, gzipSync(Buffer.concat(blocks), { level: 9 }))
  await writeFile(lockOutput, await readFile(join(directory, "Cargo.lock")))
  await writeFile(licenseOutput, await licenses(vendor))
  console.log(`${files.length} files in ${output}`)
} finally {
  await rm(directory, { recursive: true, force: true })
}
