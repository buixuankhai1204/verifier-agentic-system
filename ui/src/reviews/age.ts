const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ['day', 86_400_000],
  ['hour', 3_600_000],
  ['minute', 60_000],
];

const formatter = new Intl.RelativeTimeFormat('en', { numeric: 'auto' });

export function ageOf(createdAt: string, now: number): string {
  const elapsed = now - Date.parse(createdAt);
  if (Number.isNaN(elapsed)) {
    return 'at an unknown time';
  }
  for (const [unit, size] of UNITS) {
    if (elapsed >= size) {
      return formatter.format(-Math.floor(elapsed / size), unit);
    }
  }
  return 'just now';
}
