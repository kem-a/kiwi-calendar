// gcal-weather-info.c
//
// Copyright (C) 2017 Florian Brosch <flo.brosch@gmail.com>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

/// The weather of one day.
#[derive(Clone, Debug, PartialEq)]
pub struct GcalWeatherInfo {
    /// The day this information belongs to.
    pub date: glib::Date,
    /// The icon name indicating the weather.
    pub icon_name: String,
    /// The temperature to display.
    pub temperature: String,
}
