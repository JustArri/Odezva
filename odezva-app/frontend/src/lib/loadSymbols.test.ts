import { expect, test } from 'bun:test';
import * as THREE from 'three';
import { devicePlace } from './loadSymbols';

const v = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);

test('the device sits halfway along the path, on the run that holds it', () => {
    // 4 along x, then 2 along y: the middle, 3 in, lies on the x run.
    const place = devicePlace(v(0, 0, 0), v(4, 2, 0));
    expect(place.total).toBeCloseTo(6);
    expect(place.middle.toArray()).toEqual([3, 0, 0]);
    expect(place.direction.toArray()).toEqual([1, 0, 0]);
    expect(place.room).toBeCloseTo(2);
});

test('a straight path keeps its direction and has the whole run for room', () => {
    const place = devicePlace(v(1, 1, 10), v(1, 1, 0));
    expect(place.points).toHaveLength(2);
    expect(place.direction.toArray()).toEqual([0, 0, -1]);
    expect(place.middle.toArray()).toEqual([1, 1, 5]);
    expect(place.room).toBeCloseTo(10);
});
