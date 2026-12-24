// How musical keys are shown (the device setting `keyNotation`), for every component that
// shows one. Keys themselves are stored and sorted as Camelot codes either way.
import type { KeyNotation } from '@scdj/types';

export const keyDisplay = $state<{ notation: KeyNotation }>({ notation: 'camelot' });
