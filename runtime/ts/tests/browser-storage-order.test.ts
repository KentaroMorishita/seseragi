import { expect, test } from "bun:test"
import {
  createNamespacedStorageHost,
  createWindowStorageHost,
} from "../src/browser/provider-storage"

function storage(names: string[]) {
  return {
    get length() {
      return names.length
    },
    key: (index: number) => names[index] ?? null,
  }
}

test("window storage snapshots keys in Unicode scalar order", () => {
  const names = ["a😀", "a", "a\uE000", "aa"]
  const host = createWindowStorageHost({
    localStorage: storage(names),
    sessionStorage: storage(["session"]),
  } as Window)
  const keys = host.keys("local")
  names.push("later")
  expect(keys).toEqual(["a", "aa", "a\uE000", "a😀"])
  expect(host.keys("session")).toEqual(["session"])
})

test("namespaced storage orders only the application keys by scalar", () => {
  const host = createWindowStorageHost({
    sessionStorage: storage(["app:😀", "other", "app:\uE000", "app:"]),
  } as Window)
  const application = createNamespacedStorageHost(host, "app:")
  expect(application.keys("session")).toEqual(["", "\uE000", "😀"])
})
