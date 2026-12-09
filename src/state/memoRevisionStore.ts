import { create } from 'zustand';

export const useMemoRevisionStore = create<{
    revision: number;
    invalidate(): void;
}>((set) => ({
    revision: 0,
    invalidate() {
        set((state) => ({ revision: state.revision + 1 }));
    }
}));
