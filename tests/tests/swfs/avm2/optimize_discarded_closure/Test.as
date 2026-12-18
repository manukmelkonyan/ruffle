// mxmlc -target-player=32.0 -swf-version=43 -static-link-runtime-shared-libraries=true -optimize=true -debug=false -omit-trace-statements=false -output test.swf Test.as
package {
    import flash.display.Sprite;

    // Each `(function():void {});` statement compiles to `newfunction` + `pop`.
    public class Test extends Sprite {
        public var val:int = 10;

        public function Test() {
            trace("// discardOnly");
            trace(discardOnly(4));

            trace("// noScopeReads");
            trace(noScopeReads());

            trace("// staticDiscard");
            trace(staticDiscard(3));

            trace("// withScope");
            trace(withScope({foo: "a", bar: 2}));

            trace("// capturingClosure");
            trace(capturingClosure(5));

            trace("// useArguments");
            trace(useArguments(7, "seven"));

            trace("// tryCatch");
            trace(tryCatch(0));
            trace(tryCatch(1));

            trace("// inLoop");
            trace(inLoop(5));

            trace("// inBranch");
            trace(inBranch(1));
            trace(inBranch(-1));
            trace(inBranch(0));

            trace("// realClosureUsed");
            trace(realClosureUsed(6));

            trace("// realClosureNoOtherScopeReads");
            trace(realClosureNoOtherScopeReads());

            trace("// closureAsCondition");
            trace(closureAsCondition());

            trace("// negatedClosureAsCondition");
            trace(negatedClosureAsCondition());

            trace("// commaDiscard");
            trace(commaDiscard("middle"));

            trace("// logicalDiscard");
            trace(logicalDiscard(null));
            trace(logicalDiscard("x"));
        }

        public function discardOnly(a:int):int {
            (function():void {});
            return a + 1;
        }

        public function noScopeReads():int {
            (function():void {});
            return this.val * 2;
        }

        public static function staticDiscard(a:int):String {
            (function():void {});
            return "static " + a;
        }

        public function withScope(o:Object):String {
            (function():void {});
            with (o) {
                (function():void {});
                return foo + "," + bar;
            }
        }

        public function capturingClosure(n:int):int {
            (function():void {});
            var counter:int = n;
            var inc:Function = function():void {
                (function():void {});
                counter++;
            };
            (function():void {});
            inc();
            inc();
            return counter;
        }

        public function useArguments(a:int, b:String):String {
            (function():void {});
            return arguments.length + " " + arguments[0] + " " + arguments[1];
        }

        public function tryCatch(v:int):String {
            var result:String = "start";
            try {
                (function():void {});
                result += " try";
                if (v > 0) {
                    throw new Error("boom " + v);
                }
                (function():void {});
                result += " noerror";
            } catch (e:Error) {
                (function():void {});
                result += " catch " + e.message;
            } finally {
                (function():void {});
                result += " finally";
            }
            (function():void {});
            return result;
        }

        public function inLoop(n:int):int {
            var sum:int = 0;
            for (var i:int = 0; i < n; i++) {
                (function():void {});
                sum += i;
            }
            var j:int = 0;
            do {
                (function():void {});
                j++;
            } while (j < n);
            return sum * 100 + j;
        }

        public function inBranch(v:int):String {
            if (v > 0) {
                (function():void {});
                return "positive";
            } else if (v < 0) {
                (function():void {});
            } else {
                (function():void {});
                return "zero";
            }
            return "negative";
        }

        public function realClosureUsed(n:int):int {
            var f:Function = function(k:int):int {
                return k * n;
            };
            var direct:int = (function():int {
                return 7;
            })();
            return f(3) + direct;
        }

        public function realClosureNoOtherScopeReads():int {
            (function():void {});
            return (function():int {
                return val + 1;
            })();
        }

        public function closureAsCondition():String {
            if (function():void {}) {
                return "truthy";
            }
            return "falsy";
        }

        public function negatedClosureAsCondition():String {
            if (!(function():void {})) {
                return "falsy";
            }
            return "truthy";
        }

        public function commaDiscard(s:String):String {
            return "before " + ((function():void {}), s) + " after";
        }

        public function logicalDiscard(o:Object):String {
            (o || function():void {});
            var a:String = "or " + ((o || function():void {}), o);
            var b:String = "and " + ((o && function():void {}), o);
            return a + ", " + b;
        }
    }
}
