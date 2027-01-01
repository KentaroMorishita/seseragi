import { readFile } from "node:fs/promises"
import { resolve } from "node:path"

export async function readProjectStdout(directory: string): Promise<string> {
  const manifest = resolve(directory, "project.expect.json")
  const { stdout } = JSON.parse(await readFile(manifest, "utf8"))
  if (typeof stdout !== "string" || stdout.length === 0) {
    throw new Error(`${manifest} requires stdout`)
  }
  return readFile(resolve(directory, stdout), "utf8")
}
