// The bundle entry that `withWiretrace` puts in front of the app's own entry in development builds
// on iOS and Android: the SDK starts first, then the app runs as it always does.
// oxlint-disable import/no-unassigned-import -- both imports run only for their side effects, in this order
import "./auto"
import "wiretrace:app-entry"
