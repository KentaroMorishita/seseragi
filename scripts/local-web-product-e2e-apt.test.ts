import { afterEach, describe, expect, test } from "bun:test"
import { execFileSync } from "node:child_process"
import {
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"

const repositoryRoot = path.resolve(import.meta.dir, "..")
const script = path.join(import.meta.dir, "local-web-product-e2e-apt.sh")
const directories: string[] = []

async function aptDirectory(): Promise<string> {
  const root = await mkdtemp(path.join(tmpdir(), "seseragi-browser-apt-"))
  directories.push(root)
  return root
}

afterEach(async () => {
  for (const directory of directories.splice(0)) {
    await rm(directory, { recursive: true, force: true })
  }
})

describe("browser APT preparation", () => {
  test("leaves out only the Microsoft repository", async () => {
    const root = await aptDirectory()
    const sources = path.join(root, "sources.list.d")
    await mkdir(sources)
    await writeFile(
      path.join(sources, "microsoft-prod.list"),
      "deb [arch=amd64] https://packages.microsoft.com/ubuntu/24.04/prod noble main\n"
    )
    await writeFile(
      path.join(sources, "microsoft-prod.sources"),
      "Types: deb\nURIs: https://packages.microsoft.com/ubuntu/26.04/prod\n"
    )
    const ubuntu = "Types: deb\nURIs: mirror+file:/etc/apt/apt-mirrors.txt\n"
    await writeFile(path.join(sources, "ubuntu.sources"), ubuntu)

    execFileSync("bash", [script, root])

    expect(await readdir(sources)).toEqual(["ubuntu.sources"])
    expect(await readFile(path.join(sources, "ubuntu.sources"), "utf8")).toBe(
      ubuntu
    )
    expect(
      await readFile(
        path.join(root, "apt.conf.d/zz-seseragi-browser-network"),
        "utf8"
      )
    ).toContain('Acquire::Retries "1";')
  })

  test("accepts a directory without extra repositories", async () => {
    const root = await aptDirectory()
    execFileSync("bash", [script, root])
    expect(await readdir(root)).toEqual(["apt.conf.d"])
  })

  test("runs before every browser installation in CI", async () => {
    const workflows = path.join(repositoryRoot, ".github/workflows")
    const prepare = "scripts/local-web-product-e2e-apt.sh"
    const install = "playwright install --with-deps"
    let installations = 0
    for (const name of await readdir(workflows)) {
      const steps = (await readFile(path.join(workflows, name), "utf8")).split(
        /^ {6}- /mu
      )
      for (const step of steps.filter((step) => step.includes(install))) {
        installations += 1
        expect(step.slice(0, step.indexOf(install)), name).toContain(prepare)
      }
    }
    expect(installations).toBeGreaterThan(0)
  })
})
