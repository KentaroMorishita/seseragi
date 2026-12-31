import { expect, test } from "bun:test"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

test("Bun and Node keep a connection only for a request that may use it", async () => {
  const directory = mkdtempSync(join(tmpdir(), "seseragi-http-pool-"))
  try {
    const probe = resolve(import.meta.dir, "http-connection-pool.probe.ts")
    const built = await Bun.build({
      entrypoints: [probe],
      outdir: directory,
      target: "node",
    })
    expect(built.success).toBe(true)
    const bundle = join(directory, "http-connection-pool.probe.js")
    await Promise.all(
      [
        ["node", bundle, "bun-process"],
        [process.execPath, probe, "bun-process"],
        ["node", bundle, "node-process"],
      ].map(async ([command, script, target]) => {
        const started = performance.now()
        const child = Bun.spawn([command!, script!, target!], {
          stdout: "pipe",
          stderr: "pipe",
          timeout: 15_000,
        })
        const [stdout, stderr, exitCode] = await Promise.all([
          new Response(child.stdout).text(),
          new Response(child.stderr).text(),
          child.exited,
        ])
        expect({ command, target, exitCode, stderr }).toEqual({
          command,
          target,
          exitCode: 0,
          stderr: "",
        })
        // Each digit is the number of the connection that served a request.
        expect(JSON.parse(stdout)).toEqual({
          shared: "001123",
          closed: "012",
          reset: "012",
          stray: "012",
          refused: "012",
          "no time": "012",
          "sent again": ["hello", "hello"],
          "begun answer": "HttpProtocolFailure after 2",
          cancelled: [true, "hello"],
          "time is up": true,
          // Node's own agent does not keep the connection of a POST, reads
          // the offered time only at the start of the header, and calls a cut
          // answer a broken connection.
          ...(target === "node-process"
            ? {
                shared: "001023",
                "begun answer": "HttpConnectionFailure after 2",
                "time is up": false,
              }
            : {}),
        })
        // The scenarios pause for 2.4 seconds. A waiting connection would
        // hold back the end for 4 more.
        expect(performance.now() - started).toBeLessThan(5_500)
      })
    )
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
}, 20_000)

test("the Node provider sends every request through the proxy of the process", async () => {
  const targets: string[] = []
  const proxy = Bun.listen({
    hostname: "127.0.0.1",
    port: 0,
    socket: {
      data(socket, bytes) {
        targets.push(bytes.toString("latin1").split(" ", 2).join(" "))
        socket.write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
      },
    },
  })
  const directory = mkdtempSync(join(tmpdir(), "seseragi-http-proxy-"))
  try {
    const probe = join(directory, "probe.ts")
    const provider = resolve(import.meta.dir, "../../providers/http-client.ts")
    await Bun.write(
      probe,
      `import { createFetchHttpClientProvider } from ${JSON.stringify(provider)}
const { exchange } = createFetchHttpClientProvider("seseragi/probe#http", "node-process")
for (const method of ["GET", "GET", "POST"]) {
  await new Promise((complete, failure) => {
    const registration = exchange(
      { method, url: "http://proxy-only.invalid/" + method, headers: [] },
      { next() {}, complete, failure, defect: failure },
      { knownLength: 0, pull: async () => ({ done: true }), cancel: async () => {} },
    )
    registration.demand(100)
  })
}
`
    )
    const built = await Bun.build({
      entrypoints: [probe],
      outdir: directory,
      target: "node",
      tsconfig: resolve(import.meta.dir, "../../providers/tsconfig.json"),
    })
    expect(built.success).toBe(true)
    const child = Bun.spawn(["node", join(directory, "probe.js")], {
      env: {
        ...process.env,
        NODE_USE_ENV_PROXY: "1",
        HTTP_PROXY: `http://127.0.0.1:${proxy.port}`,
        http_proxy: "",
        NO_PROXY: "",
        no_proxy: "",
      },
      stderr: "pipe",
      timeout: 10_000,
    })
    const stderr = await new Response(child.stderr).text()
    expect({ exitCode: await child.exited, stderr }).toEqual({
      exitCode: 0,
      stderr: "",
    })
    expect(targets).toEqual([
      "GET http://proxy-only.invalid/GET",
      "GET http://proxy-only.invalid/GET",
      "POST http://proxy-only.invalid/POST",
    ])
  } finally {
    proxy.stop(true)
    rmSync(directory, { recursive: true, force: true })
  }
}, 20_000)
