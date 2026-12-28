/** Which stations a wall screen shows: the same as the usual map, until somebody chooses otherwise on it. */
export const wallLayers = <T extends { fire: boolean; police: boolean }>(wall: T, map: T, ownStations: boolean): T => (ownStations ? wall : { ...wall, fire: map.fire, police: map.police })
