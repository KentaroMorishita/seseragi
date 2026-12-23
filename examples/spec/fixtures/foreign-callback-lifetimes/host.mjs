let kept
let settled

function callLate(callback, text) {
  try {
    return callback(text)
  } catch (error) {
    return error.name
  }
}

export function on(listener) {
  kept = listener
  return { unsubscribe: () => console.log("host: unsubscribe") }
}

export function watch(listener) {
  kept = listener
  return () => console.log("host: disposed")
}

export async function open(listener) {
  kept = listener
  return 7
}

export function close(id) {
  console.log(`host: close ${id}`)
}

export function emit(text) {
  return callLate(kept, text)
}

export async function each(visit) {
  await null
  settled = visit
  return visit("a") + visit("b")
}

export function late() {
  return callLate(settled, "c")
}

export const events = {
  tap(listener) {
    kept = listener
    return 9
  },
  off(id) {
    console.log(`host: off ${id}`)
  },
}
