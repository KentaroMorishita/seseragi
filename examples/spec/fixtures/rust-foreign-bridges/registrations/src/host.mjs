// The host keeps each listener by a number until `off` ends it.
const listeners = new Map()
let next = 0
let visitor

const register = (listener) => {
  next += 1
  listeners.set(next, listener)
  return next
}
const wait = (milliseconds) =>
  new Promise((resolve) => setTimeout(resolve, milliseconds))
const call = (callback, text) => {
  try {
    return callback(text)
  } catch {
    return "closed"
  }
}
const all = (text) =>
  [...listeners.values()].map((listener) => call(listener, text)).join(" ")

export const on = (listener) => register(listener)
export const onSlowly = async (listener) => {
  await wait(150)
  return register(listener)
}
export const onMixed = (now, listener) => {
  call(now, "start")
  return register(listener)
}
export const onRefused = () => {
  throw new Error("no more listeners")
}
export const off = (id) => {
  // A listener is closed before the host is asked to let go of it.
  const last = call(listeners.get(id), "last")
  listeners.delete(id)
  offs.push(last)
}
const offs = []
export const released = () => offs.join(" ")
export const emit = async (text) => {
  await wait(1)
  return all(text)
}
export const emitNow = (text) => all(text)
export const each = async (visit) => {
  visitor = visit
  const first = call(visit, "a")
  await wait(5)
  return `${first} ${call(visit, "b")}`
}
export const visitLater = async () => call(visitor, "c")
export const count = () => listeners.size
