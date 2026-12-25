/**
 * `@js-joda/timezone` keeps one name for the zones that share rules, and it is
 * a link in the IANA database for these. The value is the name that IANA has.
 */
export const canonicalZoneNames: Readonly<Record<string, string>> = {
  "America/Fort_Wayne": "America/Indiana/Indianapolis",
  "America/Godthab": "America/Nuuk",
  "Asia/Brunei": "Asia/Kuching",
  "Asia/Kuala_Lumpur": "Asia/Singapore",
  "Asia/Rangoon": "Asia/Yangon",
  "Etc/GMT-0": "Etc/GMT",
  "Etc/UCT": "Etc/UTC",
  "Europe/Kiev": "Europe/Kyiv",
  "Pacific/Enderbury": "Pacific/Kanton",
}
