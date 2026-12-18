package {
import flash.display.Sprite;
import flash.globalization.DateTimeFormatter;

public class Test extends Sprite {
    public function Test() {
        var dtf:DateTimeFormatter = new DateTimeFormatter("en-US");

        // Tuesday, September 6, 2005, 13:05:09.235 local time.
        var date:Date = new Date(2005, 8, 6, 13, 5, 9, 235);

        trace("// Custom patterns");
        dtf.setDateTimePattern("yyyy-MM-dd HH:mm");
        trace(dtf.format(date));
        trace("getDateTimePattern: " + dtf.getDateTimePattern());
        trace("getDateStyle: " + dtf.getDateStyle());
        trace("getTimeStyle: " + dtf.getTimeStyle());

        dtf.setDateTimePattern("yyyy-MM-dd HH:mm:ss");
        var formatted:String = dtf.format(date);
        trace(formatted);
        trace("time part: " + formatted.split(" ")[1]);

        dtf.setDateTimePattern("dd.MM.yyyy");
        trace(dtf.format(date));

        dtf.setDateTimePattern("HH:mm");
        trace(dtf.format(date));

        trace("// Same day comparison");
        dtf.setDateTimePattern("dd.MM.yyyy");
        trace(dtf.format(date) == dtf.format(new Date(2005, 8, 6, 23, 59, 59)));
        trace(dtf.format(date) == dtf.format(new Date(2005, 8, 7, 0, 0, 0)));

        trace("// Field widths");
        test(dtf, "y yy yyy yyyy", date);
        test(dtf, "M MM MMMM", date);
        test(dtf, "d dd", date);
        test(dtf, "EEEE", date);
        test(dtf, "h hh H HH K KK k kk a", date);
        test(dtf, "m mm s ss", date);
        test(dtf, "S SS SSS SSSS SSSSS", date);
        test(dtf, "y yy yyyy M MM d dd", new Date(2009, 0, 2, 3, 4, 5, 6));

        trace("// Hours around midnight and noon");
        var hours:String = "h hh H HH K KK k kk a";
        test(dtf, hours, new Date(2005, 8, 6, 0, 7, 0));
        test(dtf, hours, new Date(2005, 8, 6, 11, 7, 0));
        test(dtf, hours, new Date(2005, 8, 6, 12, 7, 0));
        test(dtf, hours, new Date(2005, 8, 6, 23, 7, 0));

        trace("// Sequences longer than supported");
        test(dtf, "MMMMMM", date);
        test(dtf, "dddd", date);
        test(dtf, "EEEEEEE", date);
        test(dtf, "aa", date);
        test(dtf, "hhh", date);
        test(dtf, "mmmm", date);

        trace("// Quoted text and other characters");
        test(dtf, "EEEE, MMMM d, yyyy 'at' h 'o''clock' a", date);
        test(dtf, "mm''ss''", date);
        test(dtf, "'yyyy' yyyy", date);
        test(dtf, "HH:mm 'unterminated quote", date);
        test(dtf, "yyyy/MM/dd - HH:mm:ss.SSS", date);

        trace("// formatUTC");
        var utcDate:Date = new Date(Date.UTC(2005, 8, 6, 22, 30, 15, 500));
        dtf.setDateTimePattern("yyyy-MM-dd HH:mm:ss.SSS");
        trace(dtf.formatUTC(utcDate));
        trace(dtf.formatUTC(new Date(Date.UTC(1999, 11, 31, 23, 59, 59))));
    }

    private function test(dtf:DateTimeFormatter, pattern:String, date:Date):void {
        dtf.setDateTimePattern(pattern);
        trace("\"" + pattern + "\" -> \"" + dtf.format(date) + "\"");
    }
}
}
