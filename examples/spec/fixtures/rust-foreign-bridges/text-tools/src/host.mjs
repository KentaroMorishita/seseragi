export const add = (left, right) => left + right
export const shout = (text) => `${text.toUpperCase()}!`
export const total = (values) => values.reduce((sum, value) => sum + value, 0)
export const words = (text) => text.split(" ")
export const join = (separator, ...parts) => parts.join(separator)
export const greeting = () => "hello from the host"
export const lookup = (key) => {
  if (key === "missing") {
    throw new Error(`no entry for ${key}`)
  }
  return `value of ${key}`
}
export const unused = () => 0
