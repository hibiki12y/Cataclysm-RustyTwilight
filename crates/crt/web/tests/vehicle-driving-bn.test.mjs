import assert from 'node:assert/strict';
import test from 'node:test';

import {
  bnAction,
  MAX_UNANSWERED_STRIDES,
  STRIDE_INTERVAL_MS,
  translateDomKey,
} from '../protocol.js';

const scenarioBase = {
  map: true,
  mode: 'move',
  editing: false,
  question: null,
  overmap_mini: { kind: 'scenario' },
};
const driving = { ...scenarioBase, hud: { pace: { by: 'driving', speed: 2 } } };
const walking = { ...scenarioBase, hud: { pace: { by: 'walking' } } };
const bn = { keymap: 'bn' };

test('control_vehicle uses named scenario action instead of legacy $ console', () => {
  assert.deepEqual(bnAction('control_vehicle', walking), {
    key: '^',
    kind: 'command',
    command: { cmd: 'action', id: 'control_vehicle' },
  });
  assert.deepEqual(translateDomKey({ key: '^' }, walking, bn), {
    kind: 'command',
    command: { cmd: 'action', id: 'control_vehicle' },
  });
  assert.deepEqual(translateDomKey({ key: '^' }, driving, bn), {
    kind: 'command',
    command: { cmd: 'action', id: 'control_vehicle' },
  });
});

test('driving coasts on dot/5 and pulls handbrake on Space', () => {
  assert.deepEqual(translateDomKey({ key: '.' }, driving, bn), {
    kind: 'command',
    command: { cmd: 'press', key: { char: '.' } },
  });
  assert.deepEqual(translateDomKey({ key: '5' }, driving, bn), {
    kind: 'command',
    command: { cmd: 'press', key: { char: '.' } },
  });
  assert.deepEqual(translateDomKey({ key: ' ' }, driving, bn), {
    kind: 'command',
    command: { cmd: 'press', key: { char: '5' } },
  });
  assert.deepEqual(bnAction('pause', driving), {
    key: '.',
    kind: 'command',
    command: { cmd: 'press', key: { char: '.' } },
  });
  assert.deepEqual(bnAction('jump', driving), {
    key: 'Space',
    kind: 'command',
    command: { cmd: 'press', key: { char: '5' } },
  });
});

test('driving supports 8-way keys including diagonals in both square and isometric views', () => {
  const cases = [
    ['7', '7'], ['y', '7'],
    ['9', '9'], ['u', '9'],
    ['1', '1'], ['b', '1'],
    ['3', '3'], ['n', '3'],
  ];
  for (const [key, expected] of cases) {
    for (const projection of ['square', 'isometric']) {
      assert.deepEqual(translateDomKey({ key }, driving, { keymap: 'bn', projection }), {
        kind: 'command',
        command: { cmd: 'press', key: { char: expected } },
      }, `${key} (${projection})`);
    }
  }
  for (const [key, dir] of [['ArrowUp', 'up'], ['ArrowDown', 'down'], ['ArrowLeft', 'left'], ['ArrowRight', 'right'], ['8', 'up'], ['2', 'down'], ['4', 'left'], ['6', 'right'], ['k', 'up'], ['j', 'down'], ['h', 'left'], ['l', 'right']]) {
    assert.deepEqual(translateDomKey({ key }, driving, bn), {
      kind: 'command',
      command: { cmd: 'press', key: dir },
    }, key);
  }
});

test('vehicle-controls popup routes single-key q and s directly without quitting', () => {
  const popup = {
    mode: 'panel',
    map: false,
    overmap_mini: { kind: 'scenario' },
    list: {
      id: 'vehicle-controls',
      rows: [
        { id: 113, shortcut: 'q', enabled: true, command: { cmd: 'choose', panel: 'vehicle-controls', row: 113, action: ' ' } },
        { id: 115, shortcut: 's', enabled: true, command: { cmd: 'choose', panel: 'vehicle-controls', row: 115, action: ' ' } },
        { id: 100, shortcut: 'd', enabled: true, command: { cmd: 'choose', panel: 'vehicle-controls', row: 100, action: ' ' } },
      ],
    },
  };
  assert.deepEqual(translateDomKey({ key: 'q' }, popup, bn), {
    kind: 'command',
    command: { cmd: 'choose', panel: 'vehicle-controls', row: 113, action: '.' },
  });
  assert.deepEqual(translateDomKey({ key: 's' }, popup, bn), {
    kind: 'command',
    command: { cmd: 'choose', panel: 'vehicle-controls', row: 115, action: '.' },
  });
  assert.deepEqual(translateDomKey({ key: 'd' }, popup, bn), {
    kind: 'command',
    command: { cmd: 'choose', panel: 'vehicle-controls', row: 100, action: '.' },
  });
  assert.deepEqual(translateDomKey({ key: ' ' }, popup, bn), {
    kind: 'command',
    command: { cmd: 'press', key: 'esc' },
  });
});

test('auto-travel cadence constants match 28 ms backend stride pacing', () => {
  assert.equal(STRIDE_INTERVAL_MS, 28);
  assert.equal(MAX_UNANSWERED_STRIDES, 10);
});

test('uppercase K tracks a vehicle while lowercase k only moves the cursor', () => {
  for (const panel of ['examine', 'vehicle-controls']) {
    const popup = {
      ...scenarioBase, map: false, mode: 'panel',
      list: { id: panel, rows: [{ id: 75, shortcut: 'K', enabled: true }] },
    };
    assert.deepEqual(translateDomKey({ key: 'K', shiftKey: true }, popup, bn), {
      kind: 'command', command: { cmd: 'choose', panel, row: 75, action: '.' },
    });
    assert.notEqual(translateDomKey({ key: 'k' }, popup, bn)?.command?.cmd, 'choose');
    assert.notEqual(translateDomKey({ key: 'K', repeat: true }, popup, bn)?.command?.cmd, 'choose');
  }
});
