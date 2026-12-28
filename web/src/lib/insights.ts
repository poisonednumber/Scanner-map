export const insightsViews = [{ id: 'now', name: 'Now' }, { id: 'activity', name: 'Activity' }, { id: 'accuracy', name: 'Accuracy' }, { id: 'earlier', name: 'Earlier' }] as const
export type InsightsView = (typeof insightsViews)[number]['id']
/** Which part a link asks for; the first when it names none, or one that isn't there. */
export const insightsView = (asked: string | null): InsightsView => insightsViews.find((v) => v.id === asked)?.id ?? 'now'
