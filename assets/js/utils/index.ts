export * from './bind';
export * from './async';
export * from './pipe';
export * from './random';
export * from './canvas';
export * from './cont';
export * from './observer';
export * from './dom';
export * from './tuple';
export * from './validator';

declare global {
    interface Window {
        Date: typeof Date;
        Event: typeof Event;
        File: typeof File;
        JSON: typeof JSON;
        KeyboardEvent: typeof KeyboardEvent;
        String: typeof String;
        Uint8Array: typeof Uint8Array;
        atob: typeof atob;
        btoa: typeof btoa;
        fetch: typeof fetch;
        readonly history: History;
        localStorage: Storage;
        readonly navigator: Navigator;
        location: Location;
        URLSearchParams: typeof URLSearchParams;
        addEventListener(
            type: string,
            listener: EventListenerOrEventListenerObject,
            options?: boolean | AddEventListenerOptions
        ): void;
        removeEventListener(
            type: string,
            listener: EventListenerOrEventListenerObject,
            options?: boolean | EventListenerOptions
        ): void;
    }
}
