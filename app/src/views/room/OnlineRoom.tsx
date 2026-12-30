import { joinedRoom } from '../../lan/lan'
import { Room } from '../Room'
import { Rejoining } from './Rejoining'
import { RoomProvider } from './model'

/**
 * The room route, on the server's side of the seam.
 *
 * The one place `onlineRoom()` is wired up, the way `store/tweakspaceInstance`
 * is the one place the tweak workspace meets Tauri.
 */
export function OnlineRoom() {
	return (
		<RoomProvider value={joinedRoom()}>
			<Room />
			<Rejoining />
		</RoomProvider>
	)
}
