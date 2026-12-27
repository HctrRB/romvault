export const gamepadState = $state<{
	connected: boolean;
	name: string;
	lastButton: string;
}>({
	connected: false,
	name: '',
	lastButton: ''
});
