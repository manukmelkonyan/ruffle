package flash.globalization {
    import __ruffle__.stub_constructor;
    import __ruffle__.stub_getter;
    import __ruffle__.stub_method;

    [API("667")]
    public final class DateTimeFormatter {
        // Only en-US names and style patterns are supported, regardless of the requested locale.
        private static const MONTH_NAMES:Array = [
            "January", "February", "March", "April", "May", "June",
            "July", "August", "September", "October", "November", "December"
        ];
        private static const MONTH_ABBREVIATIONS:Array = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"
        ];
        private static const WEEKDAY_NAMES:Array = [
            "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"
        ];
        private static const WEEKDAY_ABBREVIATIONS:Array = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        private static const QUARTER_NAMES:Array = ["1st quarter", "2nd quarter", "3rd quarter", "4th quarter"];

        private var _dateStyle:String;
        private var _dateTimePattern:String;
        private var _localeIDName:String;
        private var _timeStyle:String;

        private static function throwNonNull(name:String) {
            throw new TypeError("Error #2007: Parameter " + name + " must be non-null.", 2007);
        }

        public function DateTimeFormatter(requestedLocaleIDName:String, dateStyle:String = "long", timeStyle:String = "long") {
            stub_constructor("flash.globalization.DateTimeFormatter");

            if (requestedLocaleIDName == null) {
                throwNonNull("requestedLocaleIDName");
            }

            this._localeIDName = requestedLocaleIDName;
            this.setDateTimeStyles(dateStyle, timeStyle);
        }

        public function get actualLocaleIDName():String {
            stub_getter("flash.globalization.DateTimeFormatter", "actualLocaleIDName");
            return this._localeIDName;
        }

        public function get lastOperationStatus():String {
            stub_getter("flash.globalization.DateTimeFormatter", "lastOperationStatus");
            return LastOperationStatus.NO_ERROR;
        }

        public function get requestedLocaleIDName():String {
            return this._localeIDName;
        }

        public function format(dateTime:Date):String {
            if (dateTime == null) {
                throwNonNull("dateTime");
            }

            return formatWithPattern(this._dateTimePattern, dateTime, false);
        }

        public function formatUTC(dateTime:Date):String {
            if (dateTime == null) {
                throwNonNull("dateTime");
            }

            return formatWithPattern(this._dateTimePattern, dateTime, true);
        }

        public static function getAvailableLocaleIDNames():Vector.<String> {
            stub_method("flash.globalization.DateTimeFormatter", "getAvailableLocaleIDNames");
            return new <String>["en-US"];
        }

        public function getDateStyle():String {
            return this._dateStyle;
        }

        public function getDateTimePattern():String {
            return this._dateTimePattern;
        }

        public function getFirstWeekday():int {
            stub_method("flash.globalization.DateTimeFormatter", "getFirstWeekday");
            return 0;
        }

        public function getMonthNames(nameStyle:String = "full", context:String = "standalone"):Vector.<String> {
            stub_method("flash.globalization.DateTimeFormatter", "getMonthNames");

            if (nameStyle == null) {
                throwNonNull("nameStyle");
            }

            if (context == null) {
                throwNonNull("context");
            }

            return Vector.<String>(MONTH_NAMES);
        }

        public function getTimeStyle():String {
            return this._timeStyle;
        }

        public function getWeekdayNames(nameStyle:String = "full", context:String = "standalone"):Vector.<String> {
            stub_method("flash.globalization.DateTimeFormatter", "getWeekdayNames");

            if (nameStyle == null) {
                throwNonNull("nameStyle");
            }

            if (context == null) {
                throwNonNull("context");
            }

            return Vector.<String>(WEEKDAY_NAMES);
        }

        public function setDateTimePattern(pattern:String):void {
            if (pattern == null) {
                throwNonNull("pattern");
            }

            this._dateTimePattern = pattern;
            this._dateStyle = DateTimeStyle.CUSTOM;
            this._timeStyle = DateTimeStyle.CUSTOM;
        }

        public function setDateTimeStyles(dateStyle:String, timeStyle:String):void {
            if (dateStyle == null) {
                throwNonNull("dateStyle");
            }

            if (timeStyle == null) {
                throwNonNull("timeStyle");
            }

            this._dateStyle = dateStyle;
            this._timeStyle = timeStyle;

            var datePattern:String = datePatternForStyle(dateStyle);
            var timePattern:String = timePatternForStyle(timeStyle);
            if (datePattern.length > 0 && timePattern.length > 0) {
                this._dateTimePattern = datePattern + " " + timePattern;
            } else {
                this._dateTimePattern = datePattern + timePattern;
            }
        }

        private static function datePatternForStyle(style:String):String {
            switch (style) {
                case DateTimeStyle.NONE:
                    return "";
                case DateTimeStyle.SHORT:
                    return "M/d/yyyy";
                case DateTimeStyle.MEDIUM:
                    return "MMM d, yyyy";
                default:
                    return "EEEE, MMMM d, yyyy";
            }
        }

        private static function timePatternForStyle(style:String):String {
            switch (style) {
                case DateTimeStyle.NONE:
                    return "";
                case DateTimeStyle.SHORT:
                    return "h:mm a";
                default:
                    return "h:mm:ss a";
            }
        }

        private static function isPatternLetter(ch:String):Boolean {
            return (ch >= "a" && ch <= "z") || (ch >= "A" && ch <= "Z");
        }

        private static function formatWithPattern(pattern:String, dateTime:Date, utc:Boolean):String {
            var result:String = "";
            var length:int = pattern.length;
            var i:int = 0;

            while (i < length) {
                var ch:String = pattern.charAt(i);

                if (ch == "'") {
                    // `''` is a literal quote, both inside and outside of quoted text.
                    if (pattern.charAt(i + 1) == "'") {
                        result += "'";
                        i += 2;
                        continue;
                    }

                    // An unterminated quoted section extends to the end of the pattern.
                    i++;
                    while (i < length) {
                        ch = pattern.charAt(i);
                        if (ch == "'") {
                            if (pattern.charAt(i + 1) == "'") {
                                result += "'";
                                i += 2;
                                continue;
                            }
                            i++;
                            break;
                        }
                        result += ch;
                        i++;
                    }
                    continue;
                }

                if (isPatternLetter(ch)) {
                    var count:int = 1;
                    while (pattern.charAt(i + count) == ch) {
                        count++;
                    }
                    result += formatField(ch, count, dateTime, utc);
                    i += count;
                    continue;
                }

                result += ch;
                i++;
            }

            return result;
        }

        private static function pad(value:Number, width:int):String {
            var result:String = String(value);
            while (result.length < width) {
                result = "0" + result;
            }
            return result;
        }

        private static function formatNumber(value:Number, count:int, maxWidth:int):String {
            return pad(value, Math.min(count, maxWidth));
        }

        private static function formatGmtOffset(offset:Number, separator:String):String {
            var sign:String = offset < 0 ? "-" : "+";
            var absOffset:Number = Math.abs(offset);
            return sign + pad(Math.floor(absOffset / 60), 2) + separator + pad(absOffset % 60, 2);
        }

        private static function formatLocalizedGmt(offset:Number, separator:String):String {
            if (offset == 0) {
                return "GMT";
            }
            return "GMT" + formatGmtOffset(offset, separator);
        }

        // Runs longer than the longest supported one are treated as the longest
        // documented form (e.g. `MMMMMM` as `MMMM`).
        private static function formatField(letter:String, count:int, dateTime:Date, utc:Boolean):String {
            var year:Number = utc ? dateTime.fullYearUTC : dateTime.fullYear;
            var month:Number = utc ? dateTime.monthUTC : dateTime.month;
            var day:Number = utc ? dateTime.dateUTC : dateTime.date;
            var weekday:Number = utc ? dateTime.dayUTC : dateTime.day;
            var hours:Number = utc ? dateTime.hoursUTC : dateTime.hours;

            switch (letter) {
                case "G":
                    if (count == 5) {
                        return year > 0 ? "A" : "B";
                    } else if (count >= 4) {
                        return year > 0 ? "Anno Domini" : "Before Christ";
                    }
                    return year > 0 ? "AD" : "BC";
                case "y":
                    var eraYear:Number = year > 0 ? year : 1 - year;
                    if (count == 2) {
                        return pad(eraYear % 100, 2);
                    }
                    return formatNumber(eraYear, count, 4);
                case "M":
                    if (count == 5) {
                        return String(MONTH_NAMES[month]).charAt(0);
                    } else if (count >= 4) {
                        return MONTH_NAMES[month];
                    } else if (count == 3) {
                        return MONTH_ABBREVIATIONS[month];
                    }
                    return formatNumber(month + 1, count, 2);
                case "d":
                    return formatNumber(day, count, 2);
                case "E":
                    if (count == 5) {
                        return String(WEEKDAY_NAMES[weekday]).charAt(0);
                    } else if (count >= 4) {
                        return WEEKDAY_NAMES[weekday];
                    }
                    return WEEKDAY_ABBREVIATIONS[weekday];
                case "Q":
                    var quarter:int = Math.floor(month / 3) + 1;
                    if (count >= 4) {
                        return QUARTER_NAMES[quarter - 1];
                    } else if (count == 3) {
                        return "Q" + quarter;
                    }
                    return formatNumber(quarter, count, 2);
                case "D":
                    return formatNumber(dayOfYear(year, month, day), count, 3);
                case "w":
                    return formatNumber(weekOfYear(year, month, day, weekday), count, 2);
                case "W":
                    var firstWeekdayOfMonth:int = (weekday - (day - 1) % 7 + 7) % 7;
                    return String(Math.floor((day - 1 + firstWeekdayOfMonth) / 7) + 1);
                case "F":
                    return String(Math.floor((day - 1) / 7) + 1);
                case "a":
                    return hours < 12 ? "AM" : "PM";
                case "h":
                    return formatNumber(hours % 12 == 0 ? 12 : hours % 12, count, 2);
                case "H":
                    return formatNumber(hours, count, 2);
                case "K":
                    return formatNumber(hours % 12, count, 2);
                case "k":
                    return formatNumber(hours == 0 ? 24 : hours, count, 2);
                case "m":
                    return formatNumber(utc ? dateTime.minutesUTC : dateTime.minutes, count, 2);
                case "s":
                    return formatNumber(utc ? dateTime.secondsUTC : dateTime.seconds, count, 2);
                case "S":
                    var digits:int = Math.min(count, 5);
                    var milliseconds:Number = utc ? dateTime.millisecondsUTC : dateTime.milliseconds;
                    var fraction:Number;
                    if (digits <= 3) {
                        fraction = Math.min(Math.round(milliseconds / Math.pow(10, 3 - digits)), Math.pow(10, digits) - 1);
                    } else {
                        fraction = milliseconds * Math.pow(10, digits - 3);
                    }
                    return pad(fraction, digits);
                case "z":
                case "v":
                    return formatLocalizedGmt(utc ? 0 : -dateTime.timezoneOffset, count >= 4 ? ":" : "");
                case "Z":
                    if (count >= 4) {
                        return formatLocalizedGmt(utc ? 0 : -dateTime.timezoneOffset, ":");
                    }
                    return formatGmtOffset(utc ? 0 : -dateTime.timezoneOffset, "");
                default:
                    return "";
            }
        }

        private static function dayOfYear(year:Number, month:Number, day:Number):int {
            return (Date.UTC(year, month, day) - Date.UTC(year, 0, 1)) / 86400000 + 1;
        }

        // en-US weeks start on Sunday, and week 1 is the week containing January 1.
        private static function weekOfYear(year:Number, month:Number, day:Number, weekday:Number):int {
            var daysUntilSaturday:int = 6 - weekday;
            if (month == 11 && day + daysUntilSaturday > 31) {
                return 1;
            }
            var jan1Weekday:int = (weekday - (dayOfYear(year, month, day) - 1) % 7 + 7) % 7;
            return Math.floor((dayOfYear(year, month, day) - 1 + jan1Weekday) / 7) + 1;
        }
    }
}
