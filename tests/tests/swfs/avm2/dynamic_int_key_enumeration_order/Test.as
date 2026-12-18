// Compiled with:
// mxmlc -target-player=32.0 -swf-version=43 -static-link-runtime-shared-libraries=true -optimize=true -debug=false -omit-trace-statements=false -output test.swf Test.as
//
// Dynamic properties whose names are integers below 2^28 are stored by avmplus as
// int atoms, hashed by value into an open-addressed table. They are enumerated
// before any other key, in table slot order. Only orders that do not depend on
// string/object addresses are traced here; string keys are sorted.
package {
	import flash.display.MovieClip;

	public class Test extends MovieClip {
		public function Test() {
			EnumerationTests.run();
		}
	}
}

import flash.utils.Dictionary;

class EnumerationTests {
	public static function keysOf(o:Object):String {
		var out:Array = [];
		for (var k:* in o) {
			out.push(k);
		}
		return out.join(",");
	}

	public static function valuesOf(o:Object):String {
		var out:Array = [];
		for each (var v:* in o) {
			out.push(v);
		}
		return out.join(",");
	}

	// Traces the type of each enumerated key in order, then the int keys in
	// enumeration order and the (sorted) string keys.
	public static function mixedKeys(o:Object, sortInts:Boolean):String {
		var types:Array = [];
		var ints:Array = [];
		var strs:Array = [];
		for (var k:* in o) {
			types.push(typeof k);
			if (typeof k == "number") {
				ints.push(k);
			} else {
				strs.push(k);
			}
		}
		if (sortInts) {
			ints.sort(Array.NUMERIC);
		}
		strs.sort();
		return "types=" + types.join(",") + " ints=" + ints.join(",") + " strings=" + strs.join(",");
	}

	public static function run():void {
		var o:Object;
		var d:Dictionary;
		var i:int;
		var visited:Array;
		var k:*;

		trace("// ascending 1..162, for each");
		o = {};
		for (i = 1; i <= 162; i++) {
			o[i] = i;
		}
		trace(valuesOf(o));

		trace("// ascending 1..162, for in");
		trace(keysOf(o));

		trace("// descending 162..1");
		o = new Object();
		for (i = 162; i >= 1; i--) {
			o[i] = i;
		}
		trace(keysOf(o));

		trace("// sparse and colliding keys");
		o = {};
		var sparse:Array = [1, 17, 33, 9, 25, 2, 64, 1000, 4096, 3, 100000, 268435455, 7, 48, 16];
		for (i = 0; i < sparse.length; i++) {
			o[sparse[i]] = i;
		}
		trace(keysOf(o));
		trace(valuesOf(o));

		trace("// sparse and colliding keys, reverse insertion");
		o = {};
		for (i = sparse.length - 1; i >= 0; i--) {
			o[sparse[i]] = i;
		}
		trace(keysOf(o));

		trace("// object literal with int keys");
		o = {1: "a", 9: "b"};
		trace(keysOf(o));
		o = {3: "c", 11: "k", 19: "s", 1: "a", 5: "e"};
		trace(keysOf(o));
		o = {5: "e", 1: "a", 19: "s", 11: "k", 3: "c"};
		trace(keysOf(o));

		trace("// numeric string keys");
		o = {};
		for (i = 20; i < 32; i++) {
			o[i] = i;
		}
		o["5"] = "5";
		o["3"] = "3";
		o["268435455"] = "268435455";
		o["05"] = "05";
		o["-1"] = "-1";
		o["1.5"] = "1.5";
		o["268435456"] = "268435456";
		o["4294967295"] = "4294967295";
		o["abc"] = "abc";
		trace(mixedKeys(o, false));

		trace("// int keys are enumerated before string keys");
		o = {};
		o.b = 1;
		o.a = 2;
		o[2] = 3;
		o.c = 4;
		o[1] = 5;
		o["z"] = 6;
		o[30] = 7;
		trace(mixedKeys(o, true));
		o = {b: 1, 7: 2, a: 3, 4: 4};
		trace(mixedKeys(o, true));

		trace("// delete then re-add, no rehash");
		o = {};
		for (i = 1; i <= 4; i++) {
			o[i] = i;
		}
		delete o[2];
		trace(keysOf(o));
		o[2] = 2;
		trace(keysOf(o));

		trace("// delete then re-add, same-capacity rehash");
		o = {};
		for (i = 1; i <= 5; i++) {
			o[i] = i;
		}
		delete o[3];
		trace(keysOf(o));
		o[3] = 3;
		trace(keysOf(o));

		trace("// delete everything, re-add descending");
		o = {};
		for (i = 1; i <= 10; i++) {
			o[i] = i;
		}
		for (i = 1; i <= 10; i++) {
			delete o[i];
		}
		trace("[" + keysOf(o) + "]");
		for (i = 26; i >= 17; i--) {
			o[i] = i;
		}
		trace(keysOf(o));

		trace("// setPropertyIsEnumerable(false) on an int key");
		o = {};
		for (i = 1; i <= 5; i++) {
			o[i] = i;
		}
		o.setPropertyIsEnumerable("3", false);
		trace(keysOf(o));
		o.setPropertyIsEnumerable("3", true);
		trace(keysOf(o));

		trace("// delete and add while enumerating");
		o = {};
		for (i = 1; i <= 10; i++) {
			o[i] = i;
		}
		visited = [];
		for (k in o) {
			visited.push(k);
			if (k == 3) {
				delete o[3];
				delete o[8];
				o[0] = 0;
				o[15] = 15;
			}
		}
		trace(visited.join(","));
		trace(keysOf(o));

		trace("// table grows while enumerating");
		o = {};
		for (i = 1; i <= 8; i++) {
			o[i] = i;
		}
		o[17] = 17;
		o[18] = 18;
		trace(keysOf(o));
		visited = [];
		for (k in o) {
			visited.push(k);
			if (k == 4) {
				o[40] = 40;
				o[41] = 41;
			}
		}
		trace(visited.join(","));
		trace(keysOf(o));

		trace("// table rehashes in place while enumerating");
		o = {};
		for (i = 1; i <= 10; i++) {
			o[i] = i;
		}
		delete o[9];
		visited = [];
		for (k in o) {
			visited.push(k);
			if (k == 2) {
				o[17] = 17;
				o[33] = 33;
			}
		}
		trace(visited.join(","));
		trace(keysOf(o));

		trace("// nested enumeration of the same object");
		o = {};
		for (i = 1; i <= 6; i++) {
			o[i * 3] = i;
		}
		visited = [];
		for (k in o) {
			visited.push(k);
			if (k == 6) {
				visited.push("[" + keysOf(o) + "]");
			}
		}
		trace(visited.join(","));

		trace("// Dictionary with int keys");
		d = new Dictionary();
		for (i = 0; i < sparse.length; i++) {
			d[sparse[i]] = i;
		}
		trace(keysOf(d));
		d = new Dictionary(true);
		for (i = 162; i >= 1; i--) {
			d[i] = i;
		}
		trace(valuesOf(d));

		trace("// Dictionary with int and object keys");
		d = new Dictionary();
		d[5] = "5";
		d[3] = "3";
		d[21] = "21";
		d[1] = "1";
		d[EnumerationTests] = "class";
		visited = [];
		for (k in d) {
			visited.push(k === EnumerationTests ? "class" : k);
		}
		trace(visited.join(","));
	}
}
