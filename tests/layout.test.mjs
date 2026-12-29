import test from 'node:test'
import assert from 'node:assert/strict'
import { snap, bounds } from '../src/layout.ts'
const main = { width: 2560, height: 1440, x: 0, y: 0 },
  side = { x: 2560, y: 360, width: 1920, height: 1080 }
const tablet = { width: 2360, height: 1640, x: 200, y: 1440 }
test('negative left edge with top alignment', () =>
  assert.deepEqual(snap({ ...tablet, x: -2400, y: 22 }, [main], 60), { ...tablet, x: -2360, y: 0 }))
test('right edge cannot overlap the internal panel', () =>
  assert.equal(snap({ ...tablet, x: 4290, y: 355 }, [main, side], 75).x, 4480))
test('bottom offset and top snap', () => {
  assert.deepEqual(snap(tablet, [main, side], 55), tablet)
  assert.equal(snap({ ...tablet, y: -1500 }, [main], 50).y, -1640)
})
test('extreme drags keep a traversable edge', () => {
  const v = snap({ ...tablet, x: 60000, y: 60000 }, [main], 45)
  assert.ok((v.x === 2560 && v.y <= 1344) || (v.y === 1440 && v.x <= 2464))
})
test('vertical phone and negative origins', () => {
  const b = bounds([main, { x: -1440, y: -570, width: 1440, height: 3168 }])
  assert.deepEqual(b, { x: -1440, y: -570, width: 4000, height: 3168 })
})
