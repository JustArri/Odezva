import * as THREE from 'three';

const names = ['x', 'y', 'z'] as const;
// The axes' own colors, lightened a little so the letters read on dark and light backgrounds.
export const axisColors = ['#ff5a5a', '#45d145', '#5b8cff'];

/**
 * Axes of `length` from the origin, red x, green y and blue z, with their letters at the
 * tips. The letters keep their size on screen, so they read at any zoom.
 */
export function labeledAxes(length: number): THREE.Group {
    const group = new THREE.Group();
    group.add(new THREE.AxesHelper(length));
    names.forEach((name, axis) => {
        const label = new THREE.Sprite(
            new THREE.SpriteMaterial({
                map: letter(name, axisColors[axis]),
                sizeAttenuation: false,
                depthTest: false,
                transparent: true
            })
        );
        label.scale.setScalar(0.018);
        label.renderOrder = 10;
        label.position.setComponent(axis, length * 1.12);
        group.add(label);
    });
    return group;
}

function letter(text: string, color: string): THREE.CanvasTexture {
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 64;
    const context = canvas.getContext('2d')!;
    context.font = 'bold 44px system-ui, sans-serif';
    context.textAlign = 'center';
    context.textBaseline = 'middle';
    context.lineWidth = 8;
    context.strokeStyle = 'rgba(0, 0, 0, 0.55)';
    context.strokeText(text, 32, 34);
    context.fillStyle = color;
    context.fillText(text, 32, 34);
    const texture = new THREE.CanvasTexture(canvas);
    texture.colorSpace = THREE.SRGBColorSpace;
    return texture;
}
