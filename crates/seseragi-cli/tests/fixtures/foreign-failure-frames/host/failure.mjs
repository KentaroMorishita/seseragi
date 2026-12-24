// Neither call is in the tail position, so every host keeps its frame.
function inner(label) {
  throw new Error(`inner ${label}`)
}

export function named(label) {
  const value = inner(label)
  return `${value}`
}
