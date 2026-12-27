// An anonymous watchlist of twelve companies completing the two moving rows.
// Cash is in millions of USD. Each price series ends at its own anchor.
const histories = [
  {
    mark: 'rays',
    price: 126.4,
    trend: 0.24,
    pe: 21.4,
    peBand: [15.2, 18.8, 23.0, 27.4, 32.8],
    targets: { bear: 100, base: 132, bull: 158, rev: 'v2' },
    margin: [30.7, 32.5, 31.2, 35.1, 36.6, 38.1, 39.2, 40.6],
    cash: [410, 580, 620, 790, 940, 1080, 1230, 980],
  },
  {
    mark: 'fold',
    price: 220,
    trend: 0.08,
    pe: 28.6,
    peBand: [21.0, 24.8, 27.9, 31.2, 36.5],
    targets: { bear: 195, base: 240, bull: 275, rev: 'v1' },
    margin: [45.2, 45.8, 45.1, 45.4, 46, 45.5, 46.2, 46.2],
    cash: [26200, 21900, 18200, 19900, 28400, 22300, 20500, 23100],
  },
  {
    mark: 'orbit',
    price: 568.4,
    trend: 0.17,
    pe: 34.2,
    peBand: [22.5, 27.0, 31.4, 36.8, 44.0],
    targets: { bear: 480, base: 560, bull: 640, rev: 'v1' },
    margin: [73.3, 75.1, 74.8, 76, 75.5, 74.9, 73.4, 72.2],
    cash: [12800, 12100, 14500, 15600, 16200, 17400, 19600, 20200],
  },
  {
    mark: 'steps',
    price: 541.2,
    trend: -0.02,
    pe: 31.8,
    peBand: [24.2, 27.6, 30.9, 34.4, 39.8],
    targets: { bear: 470, base: 565, bull: 630, rev: 'v2' },
    margin: [68.9, 69.6, 70.3, 69.8, 69.2, 68.9, 69.6, 69.1],
    cash: [18100, 20700, 21600, 19800, 20500, 21900, 20300, 21000],
  },
  {
    mark: 'weave',
    price: 196.3,
    trend: 0.13,
    pe: 24.5,
    peBand: [18.4, 21.2, 24.0, 27.5, 33.1],
    targets: { bear: 168, base: 210, bull: 245, rev: 'v1' },
    margin: [56.1, 56.8, 56.4, 57.6, 58.8, 57.5, 58.1, 57.9],
    cash: [15100, 17100, 14600, 13800, 14500, 17400, 15900, 16300],
  },
  {
    mark: 'peak',
    price: 232.1,
    trend: -0.09,
    pe: 26.9,
    peBand: [19.5, 23.1, 26.4, 30.8, 37.2],
    targets: { bear: 190, base: 245, bull: 290, rev: 'v3' },
    margin: [46.8, 48.3, 49.1, 49.9, 48.8, 50.3, 50.8, 50.1],
    cash: [8900, -820, 4200, 5100, 9800, -940, 3800, 4200],
  },
  {
    mark: 'petals',
    price: 87.64,
    trend: 0.32,
    pe: 19.8,
    peBand: [14.0, 17.5, 21.2, 25.0, 30.4],
    targets: { bear: 72, base: 98, bull: 118, rev: 'v1' },
    margin: [51.2, 50.1, 51, 52.1, 54.9, 52.6, 51.5, 53.9],
    cash: [562, 640, 591, 880, 760, 658, 843, 910],
  },
  {
    mark: 'layers',
    price: 310.82,
    trend: -0.19,
    pe: 17.6,
    peBand: [14.2, 16.5, 19.4, 22.8, 27.5],
    targets: { bear: 260, base: 335, bull: 390, rev: 'v2' },
    margin: [29.5, 30.9, 32.2, 31.5, 31.6, 30.8, 30, 29.7],
    cash: [3130, 2900, 3560, 2760, 2140, 2540, 2380, 1690],
  },
  {
    mark: 'wave',
    price: 74.19,
    trend: 0.04,
    pe: 22.1,
    peBand: [16.8, 19.2, 22.4, 26.1, 31.6],
    targets: { bear: 62, base: 82, bull: 98, rev: 'v1' },
    margin: [36.3, 37.4, 36.5, 37.1, 38.9, 41.2, 40, 42.1],
    cash: [310, 360, 290, 470, 700, 560, 580, 692],
  },
  {
    mark: 'dots',
    price: 148.32,
    trend: -0.24,
    pe: 25.3,
    peBand: [20.1, 24.0, 28.2, 32.5, 38.0],
    targets: { bear: 125, base: 162, bull: 192, rev: 'v2' },
    margin: [61.8, 62.6, 60.5, 59.8, 57.5, 60.1, 59.5, 60.9],
    cash: [1210, 1720, 1530, 990, 870, 1090, 1670, 1500],
  },
  {
    mark: 'arc',
    price: 92.76,
    trend: 0.16,
    pe: 15.9,
    peBand: [11.8, 14.0, 16.5, 19.2, 23.4],
    targets: { bear: 78, base: 102, bull: 124, rev: 'v1' },
    margin: [23.7, 24.1, 22.5, 20.3, 22.3, 23.1, 25.4, 26.4],
    cash: [1800, 1950, 1580, 1800, 2280, 2660, 2230, 2900],
  },
  {
    mark: 'tilt',
    price: 372.15,
    trend: -0.07,
    pe: 29.4,
    peBand: [21.5, 25.4, 28.8, 33.0, 38.6],
    targets: { bear: 315, base: 390, bull: 450, rev: 'v1' },
    margin: [54.3, 53, 55.8, 56.9, 56.3, 53.4, 54.6, 55.1],
    cash: [3460, 3950, 2860, 3150, 2810, 3040, 3350, 2870],
  },
];

const periods = ['2024 Q4', '2025 Q1', '2025 Q2', '2025 Q3', '2025 Q4', '2026 Q1', '2026 Q2', '2026 Q3'];

function quote({ price, trend }, index) {
  const phase = index * 1.7;
  const motion = (t) =>
    0.035 * Math.sin(t / 9 + phase) +
    0.019 * Math.sin(t / 3 - phase) +
    0.011 * Math.sin(t * 1.79 + phase);
  const closes = Array.from({ length: 40 }, (_, i) => {
    const t = i - 39;
    return Math.round(price * (1 + (t * trend) / 150 + motion(t) - motion(0)) * 100) / 100;
  });
  const change = (closes.at(-1) / closes.at(-2) - 1) * 100;
  return { closes, change };
}

export function valuationPercentile(pe, [min, p25, median, p75, max]) {
  if (pe <= min) return 0;
  if (pe >= max) return 100;
  const stops = [
    [min, 0],
    [p25, 25],
    [median, 50],
    [p75, 75],
    [max, 100],
  ];
  for (let i = 0; i < stops.length - 1; i++) {
    const [x0, y0] = stops[i];
    const [x1, y1] = stops[i + 1];
    if (pe <= x1) {
      return Math.round(y0 + ((pe - x0) / (x1 - x0 || 1)) * (y1 - y0));
    }
  }
  return 50;
}

export const stocks = histories.map((stock, i) => {
  const { closes, change } = quote(stock, i);
  const [peMin, peP25, peMedian, peP75, peMax] = stock.peBand;
  return {
    mark: stock.mark,
    price: stock.price,
    change,
    closes,
    pe: stock.pe,
    peBand: { min: peMin, p25: peP25, median: peMedian, p75: peP75, max: peMax },
    pePercentile: valuationPercentile(stock.pe, stock.peBand),
    targets: stock.targets,
    quarters: periods.map((period, j) => ({
      period,
      margin: stock.margin[j],
      cash: stock.cash[j] / 100,
    })),
  };
});

export const studyQuarters = stocks[0].quarters.slice(-2);
