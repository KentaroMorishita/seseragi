import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import { createTimeZonesProvider } from "../timezones"

const create = () => createTimeZonesProvider()

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)
