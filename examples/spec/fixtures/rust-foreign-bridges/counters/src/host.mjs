export class Counter {
  constructor(name, start) {
    this.name = name
    this.count = start
  }

  increment(by) {
    this.count += by
    return this.count
  }
}

export const names = (counters) => counters.map((counter) => counter.name).join(",")
