import { describe, expect, test } from "bun:test"
import * as Bytes from "../src/bytes"
import { createEffectExecution } from "../src/effect"
import * as Multipart from "../src/multipart"
import { Just, Nothing } from "../src/sum"

describe("Multipart and Bytes optimizations", () => {
  test("Multipart generates valid hex boundary, escapes disposition values, and streams exact body", async () => {
    const ctx = createEffectExecution().context
    let mp = Multipart.empty<unknown, never>(undefined)
    expect(mp.boundary).toMatch(/^seseragi-[0-9a-f]{36}$/)

    const r1 = Multipart.appendText('field"a\\b', "hello せせらぎ", mp)
    expect(r1.tag).toBe("Right")
    if (r1.tag === "Right") mp = r1.value

    const payload = Bytes.fromUint8Array(new Uint8Array([1, 2, 3, 4]))
    const r2 = Multipart.appendBytes(
      "file_😀",
      Just('doc"1\\2.bin'),
      Just('application/octet-stream; charset="utf-8"'),
      payload,
      mp
    )
    expect(r2.tag).toBe("Right")
    if (r2.tag === "Right") mp = r2.value

    const b = Multipart.body(mp)
    const cursor = await b.stream.open(undefined, ctx)
    const chunks: Bytes.Bytes[] = []
    while (true) {
      const next = await cursor.next(ctx)
      if (next.done) break
      chunks.push(next.value)
    }
    await cursor.close()

    const full = Bytes.concat(chunks)
    const text = new TextDecoder().decode(full)
    expect(text).toContain(
      `--${mp.boundary}\r\nContent-Disposition: form-data; name="field\\"a\\\\b"\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nhello せせらぎ\r\n`
    )
    expect(text).toContain(
      `--${mp.boundary}\r\nContent-Disposition: form-data; name="file_😀"; filename="doc\\"1\\\\2.bin"\r\nContent-Type: application/octet-stream; charset="utf-8"\r\n\r\n\u0001\u0002\u0003\u0004\r\n--${mp.boundary}--\r\n`
    )
  })

  test("parts keep their order, also when two forms share the first ones", async () => {
    type Form = Multipart.Multipart<unknown, never>
    const append = (name: string, form: Form): Form => {
      const added = Multipart.appendText(name, "v", form)
      if (added.tag !== "Right") throw new Error(`refused ${name}`)
      return added.value
    }
    const names = async (form: Form): Promise<string[]> => {
      const context = createEffectExecution().context
      const cursor = await Multipart.body(form).stream.open(undefined, context)
      const decoder = new TextDecoder()
      let text = ""
      for (
        let next = await cursor.next(context);
        !next.done;
        next = await cursor.next(context)
      ) {
        text += decoder.decode(next.value)
      }
      await cursor.close()
      return [...text.matchAll(/name="([^"]*)"/g)].map((match) => match[1]!)
    }
    const shared = append("b", append("a", Multipart.empty(undefined)))
    const left = append("left", shared)
    const right = append("right", shared)
    expect(await names(shared)).toEqual(["a", "b"])
    expect(await names(left)).toEqual(["a", "b", "left"])
    expect(await names(right)).toEqual(["a", "b", "right"])

    let many: Form = Multipart.empty(undefined)
    const expected = Array.from({ length: 20_000 }, (_, index) => `f${index}`)
    for (const name of expected) many = append(name, many)
    expect(await names(many)).toEqual(expected)
  })

  test("Multipart rejects empty/control disposition values and invalid MIME types", () => {
    const mp = Multipart.empty<unknown, never>(undefined)
    expect(Multipart.appendText("", "v", mp)).toEqual({
      tag: "Left",
      value: Multipart.InvalidMultipartFieldName(""),
    })
    expect(Multipart.appendText("bad\x1fname", "v", mp)).toEqual({
      tag: "Left",
      value: Multipart.InvalidMultipartFieldName("bad\x1fname"),
    })
    expect(Multipart.appendText("bad\x7fname", "v", mp)).toEqual({
      tag: "Left",
      value: Multipart.InvalidMultipartFieldName("bad\x7fname"),
    })
    expect(
      Multipart.appendBytes(
        "ok",
        Just("bad\r\nfile"),
        Nothing,
        Bytes.empty(undefined),
        mp
      )
    ).toEqual({
      tag: "Left",
      value: Multipart.InvalidMultipartFileName("bad\r\nfile"),
    })
    expect(
      Multipart.appendBytes(
        "ok",
        Nothing,
        Just("not a mime"),
        Bytes.empty(undefined),
        mp
      )
    ).toEqual({
      tag: "Left",
      value: Multipart.InvalidMultipartMimeType("not a mime"),
    })
  })

  test("Bytes empty, toArray, toInts, fromArray, append, and concat preserve values", () => {
    const e = Bytes.empty(undefined)
    expect(e.length).toBe(0)
    const a = Bytes.fromUint8Array(new Uint8Array([10, 20, 30]))
    const b = Bytes.fromUint8Array(new Uint8Array([40, 50]))
    expect(Bytes.toInts(a)).toEqual([10, 20, 30])
    expect(Bytes.toInts(Bytes.fromArray(Bytes.toArray(a)))).toEqual([
      10, 20, 30,
    ])
    expect(Bytes.append(e, a)).toBe(a)
    expect(Bytes.append(a, e)).toBe(a)
    expect(Bytes.toInts(Bytes.append(b, a))).toEqual([10, 20, 30, 40, 50])
    expect(Bytes.concat([])).toBe(e)
    expect(Bytes.concat([a])).toBe(a)
    expect(Bytes.toInts(Bytes.concat([a, b]))).toEqual([10, 20, 30, 40, 50])
  })
})
